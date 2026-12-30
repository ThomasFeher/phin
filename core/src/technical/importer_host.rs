//! The importer host of plan item 4.4a: one contract for every importer
//! (built-in or, from plan item 4.4b, executable plugin) plus the orchestration
//! loop that runs it.
//!
//! This is the in-code form of `doc/architecture/architecture.md` ("Import &
//! Extraction"): *probe every configured importer, then extract from the ones
//! that accepted it*. [`import_file`] implements exactly that order — probe
//! first, and only then ask the supporters for transactions — so a file a bank
//! does not understand is never handed to that bank's parser, and a broken
//! importer cannot stop the other ones.
//!
//! Two deliberate absences keep this layer small and testable:
//!
//! * **No protocol events.** The host returns plain data
//!   ([`FileOutcome`]); plan item 4.8 owns turning it into `progress`, `log`
//!   and `result`/`error` frames of `doc/architecture/core-protocol.md`. This
//!   is why the host can be unit-tested without a daemon (plan ground rule
//!   "Test the domain, not the process"), and it is planning decision 14.
//! * **The plugin side of plan item 4.4b lives HERE as [`ExecImporter`].** A
//!   plugin is an external executable per `doc/architecture/plugin-protocol.md`
//!   (JSON-Lines on its stdin/stdout, discovered from the `plugins` key of
//!   `phin.toml` per user decision G3, [`exec_importers`] wiring
//!   `transport_cfg::plugins_from_config` into the same [`import_file`] loop).
//!
//! The built-ins here are the two statement readers of plan items 4.2/4.3,
//! the GLS Kontokorrent reader of task T14, and the mailbox entry of plan
//! item 4.5 ([`BuiltInMbox]). The statement readers probe by CONTENT MARKER
//! because no filename convention exists anywhere in phin for statements
//! (planning decision 13); each one accepts only its own marker, so a bank B
//! statement is `Unsupported` as far as bank A is concerned and a GLS
//! statement is nobody's but the GLS reader's. The mailbox entry is the one
//! built-in decision 13 identifies by NAME: the `.mbox` extension
//! (case-insensitive), or — for an EXTENSION-LESS file — the mbox separator
//! `From ` at byte 0, because a Thunderbird profile stores each folder as an
//! extension-less file (`ImapMail/<server>/<Folder>`, read-only input per
//! architecture.md) whose extension cannot identify it. It never yields
//! transactions (R002, see [`BuiltInMbox]).

use std::cell::RefCell;
use std::io::Read;
use std::path::Path;

use serde_json::Map;
use serde_json::Value;

use crate::domain::annotation::Annotation;
use crate::domain::transaction::Transaction;
use crate::domain::transaction::from_stored;
use crate::technical::id::source_basename;
use crate::technical::id::transaction_base_id;
use crate::technical::link::CONF_PENDING;
use crate::technical::mail_annotate::annotation_id;
use crate::technical::mbox;
use crate::technical::parse_bank_a::ParseReport;
use crate::technical::parse_bank_a::parse_bank_a;
use crate::technical::parse_bank_b::parse_bank_b;
use crate::technical::parse_bank_gls::parse_bank_gls;
use crate::technical::pdf_text::PdfTextError;
use crate::technical::pdf_text::extract_text;
use crate::technical::plugin_proc;
use crate::technical::plugin_proc::LineRead;
use crate::technical::plugin_proc::ProcessHandle;
use crate::technical::plugin_proc::RunError;
use crate::technical::plugin_proc::Summary;
use crate::technical::transport_cfg::ConfigIssue;
use crate::technical::transport_cfg::plugin_program_issue;
use crate::technical::transport_cfg::plugin_program_path;
use crate::technical::transport_cfg::plugins_from_config;

/// The `kind` a `probe` request of `doc/architecture/plugin-protocol.md`
/// carries for statement importers (`bank-statement`); an importer of another
/// kind (a mailbox, plan item 4.5) advertises a different one.
pub const KIND_BANK_STATEMENT: &str = "bank-statement";

/// Dialect name [`ProbeKind::Dialect`] carries for the layout of fixture bank A.
pub const DIALECT_BANK_A: &str = "bank_a";
/// Dialect name [`ProbeKind::Dialect`] carries for the layout of fixture bank B.
pub const DIALECT_BANK_B: &str = "bank_b";
/// Dialect name [`ProbeKind::Dialect`] carries for the GLS Kontokorrent layout
/// (task T14).
pub const DIALECT_BANK_GLS: &str = "bank_gls";
/// Dialect name the mailbox importer [`BuiltInMbox`] carries (plan item 4.5);
/// named here so the set of dialect names lives in one place.
pub const DIALECT_MBOX: &str = "mbox";

/// The plugin timeout default of `doc/architecture/plugin-protocol.md` ("the
/// core kills a plugin after a configurable timeout (default 60 s)"), planning
/// decision 11; [`exec_importers`] hands it to every plugin discovered from
/// `phin.toml`, while a test [`ExecImporter`] carries 1 second instead.
pub const DEFAULT_PLUGIN_TIMEOUT_SECS: u64 = 60;

/// Name of the built-in bank A importer, i.e. the string an `error` event of
/// plan item 4.8 uses to name a failing importer.
const NAME_BUILT_IN_BANK_A: &str = "built-in-bank-a";
/// Name of the built-in bank B importer.
const NAME_BUILT_IN_BANK_B: &str = "built-in-bank-b";
/// Name of the built-in GLS Kontokorrent importer (task T14).
const NAME_BUILT_IN_BANK_GLS: &str = "built-in-bank-gls";
/// Name of the built-in mailbox importer of plan item 4.5.
const NAME_BUILT_IN_MBOX: &str = "built-in-mbox";

/// The pinned warning [`BuiltInMbox`] answers every extraction with: mail is
/// an ANNOTATION of a transaction, never a transaction of its own (R002,
/// `doc/architecture/architecture.md` "Mail as annotation"). The annotation
/// side (plan item 4.7) is reached through [`crate::technical::mbox`] by plan
/// item 4.8 directly, NOT through this trait's transactions channel — which
/// is exactly why [`Importer::extract_transactions`], which can only hand out
/// transactions, stays empty for a mailbox. One constant for the warning the
/// entry returns and the tests assert on, so the two cannot drift.
const MBOX_NO_TRANSACTIONS: &str = "mail importers never yield transactions (R002)";

/// Content marker identifying a bank A statement (same marker the parser of
/// plan item 4.2 checks); probed on the FIRST line, where the statement header
/// of the fixture sits.
const MARKER_BANK_A: &str = "Bank A AG";
/// Content marker identifying a bank B statement (plan item 4.3's equivalent).
const MARKER_BANK_B: &str = "Bank B N";

/// What an [`Importer`]'s probe decided about one file.
///
/// `Dialect` names the concrete format the importer recognized (used for
/// logging and for choosing among several importers of the same kind, per
/// `doc/architecture/plugin-protocol.md`); `Unsupported` means "not mine, do
/// not ask me to extract anything".
#[derive(Debug, Eq, PartialEq)]
pub enum ProbeKind {
    /// The file belongs to this importer, and the string says which dialect.
    Dialect(String),
    /// This importer does not handle the file.
    Unsupported,
}

/// What one importer's extract run produced: the records it read and the
/// problems it wants the caller to report.
///
/// No `PartialEq`: `crate::domain::annotation::Annotation` has no equality of
/// its own, and the host hands its annotations to the store instead of
/// inventing one for them.
#[derive(Debug)]
pub struct Extracted {
    /// The transactions, in the order the source document prints them. No
    /// occurrence suffix is assigned here (that is the store's job, the
    /// `append` of `crate::technical::store_transactions` reached through plan
    /// item 4.8), and duplicates are kept.
    pub transactions: Vec<Transaction>,
    /// Human readable problems, phrased for a `log` event of plan item 4.8.
    pub warnings: Vec<String>,
    /// annotations a plugin emitted for this file; mail/plugin data never
    /// becomes a transaction (R002)
    pub annotations: Vec<Annotation>,
}

/// Why an importer could not deliver transactions for a file it claimed to
/// support.
///
/// Typed, never a panic: plan item 4.8 maps this to an `error` event naming the
/// importer while the remaining importers keep running
/// (`doc/architecture/plugin-protocol.md`, "a failing importer must not break
/// the whole run").
#[derive(Debug, Eq, PartialEq)]
pub enum ImportError {
    /// The file (or the plumbing around it) could not be read at all; the
    /// string is the underlying reason. Maps to the `io` error code.
    Unreadable(String),
    /// The importer ran and failed: a converter complaint, a plugin reporting
    /// failure, a timeout, or anything else a `log`/`error` event phrases as
    /// text. (Amendment A4 moved the missing-converter case out of this
    /// variant and onto [`ImportError::ConverterMissing`], which is typed.)
    Failed(String),
    /// The PDF text converter (`pdftotext`, `doc/architecture/architecture.md`)
    /// is not installed. Typed on purpose (amendment A4): plan item 4.8 maps
    /// this variant — NEVER a message lookup — onto the `converter-missing`
    /// error code of `doc/architecture/core-protocol.md`.
    ConverterMissing,
}

/// The one contract every importer implements: built-ins (plan items 4.2/4.3),
/// the mailbox reader (plan item 4.5) and the executable plugins of plan item
/// 4.4b all speak it.
///
/// Object safe on purpose — the host holds `Box<dyn Importer>` — so the methods
/// take `&self` and a plain `&Path` and return owned data.
pub trait Importer {
    /// Stable importer name; it is what an `error` event of plan item 4.8
    /// names, so it must not change with the file it is reading.
    fn name(&self) -> String;

    /// Decide whether this importer handles `path`.
    ///
    /// Must be cheap, must never panic and must never fail: a file it cannot
    /// read (including a missing `pdftotext`) is simply [`ProbeKind::Unsupported`],
    /// because the failure becomes visible through [`Importer::extract_transactions`]
    /// of the importers that would have supported the file.
    fn probe(&self, path: &Path) -> ProbeKind;

    /// Extract the transactions of a file this importer announced as supported.
    /// Only importers whose [`Importer::probe`] said `Dialect` are ever asked.
    fn extract_transactions(&self, path: &Path) -> Result<Extracted, ImportError>;
}

/// The built-in importer of the bank A statement layout (plan item 4.2).
pub struct BuiltInBankA;

/// The built-in importer of the bank B statement layout (plan item 4.3).
pub struct BuiltInBankB;

/// The built-in importer of the GLS Kontokorrent statement layout (task T14).
pub struct BuiltInBankGls;

impl Importer for BuiltInBankA {
    fn name(&self) -> String {
        return NAME_BUILT_IN_BANK_A.to_string();
    }

    fn probe(&self, path: &Path) -> ProbeKind {
        return probe_pdf_marker(path, DIALECT_BANK_A, &|line| line.contains(MARKER_BANK_A));
    }

    fn extract_transactions(&self, path: &Path) -> Result<Extracted, ImportError> {
        let source = import_source(path);
        let report = match parse_bank_a(path, &source) {
            Err(reason) => {
                return Err(import_error_of(reason));
            }
            Ok(report) => report,
        };
        return Ok(extracted_of(report));
    }
}

impl Importer for BuiltInBankB {
    fn name(&self) -> String {
        return NAME_BUILT_IN_BANK_B.to_string();
    }

    fn probe(&self, path: &Path) -> ProbeKind {
        return probe_pdf_marker(path, DIALECT_BANK_B, &|line| line.contains(MARKER_BANK_B));
    }

    fn extract_transactions(&self, path: &Path) -> Result<Extracted, ImportError> {
        let source = import_source(path);
        let report = match parse_bank_b(path, &source) {
            Err(reason) => {
                return Err(import_error_of(reason));
            }
            Ok(report) => report,
        };
        return Ok(extracted_of(report));
    }
}

impl Importer for BuiltInBankGls {
    fn name(&self) -> String {
        return NAME_BUILT_IN_BANK_GLS.to_string();
    }

    fn probe(&self, path: &Path) -> ProbeKind {
        // Task T16: the GLS marker match is LETTER-SPACING TOLERANT (some real
        // GLS statements print their header words spaced out); the reader
        // module owns that single matcher, probe and parser alike.
        return probe_pdf_marker(
            path,
            DIALECT_BANK_GLS,
            &crate::technical::parse_bank_gls::statement_marker_matches,
        );
    }

    fn extract_transactions(&self, path: &Path) -> Result<Extracted, ImportError> {
        let source = import_source(path);
        let report = match parse_bank_gls(path, &source) {
            Err(reason) => {
                return Err(import_error_of(reason));
            }
            Ok(report) => report,
        };
        return Ok(extracted_of(report));
    }
}

/// The built-in mailbox entry of plan item 4.5: it recognizes a mailbox by
/// NAME — the `.mbox` extension (case-insensitive), or, for an
/// EXTENSION-LESS file, the mbox separator [`mbox::SEPARATOR`] at byte 0.
/// The extension half exists because mailbox content is arbitrary text no
/// content marker could single out (planning decision 13); the separator half
/// is the one narrow exception — a Thunderbird profile stores each folder as
/// an extension-less file (read-only input per architecture.md), so the
/// extension cannot identify it there. Only an extension-less file is ever
/// content-probed, and only with the one byte sequence the mbox reader itself
/// splits messages on.
///
/// It NEVER yields transactions: R002 (`doc/architecture/architecture.md`
/// "Mail as annotation") pins that mail becomes an annotation OF a
/// transaction and must never create one, so [`Importer::extract_transactions`]
/// answers the empty transactions channel with [`MBOX_NO_TRANSACTIONS`] — the
/// rule holds even THROUGH the host path, not only in the annotation code.
/// The message reader itself is [`crate::technical::mbox`]; plan item 4.7
/// turns its messages into annotations and plan item 4.8 wires that up, never
/// this trait's transactions channel.
pub struct BuiltInMbox;

impl Importer for BuiltInMbox {
    fn name(&self) -> String {
        return NAME_BUILT_IN_MBOX.to_string();
    }

    fn probe(&self, path: &Path) -> ProbeKind {
        // The extension half: claimed without reading the file, because no
        // CONTENT of an mbox file is a reliable marker (decision 13).
        if extension_is(path, "mbox") {
            return ProbeKind::Dialect(DIALECT_MBOX.to_string());
        }
        // The separator half, for EXTENSION-LESS files only: a Thunderbird
        // profile stores each folder as one (INBOX, Gesendet, ...), so the
        // extension cannot identify them. A five-byte peek at the separator
        // the mbox reader splits on is the cheap, total stand-in — a file
        // that cannot be read is declined, so the probe still cannot fail.
        // A file WITH an extension is never content-probed: the profile's
        // .msf indexes and the statement readers' files stay on their own
        // identification paths.
        if path.extension().is_none() && starts_with_mbox_separator(path) {
            return ProbeKind::Dialect(DIALECT_MBOX.to_string());
        }
        return ProbeKind::Unsupported;
    }

    fn extract_transactions(&self, _path: &Path) -> Result<Extracted, ImportError> {
        // R002, pinned: a mailbox has no transactions to extract, and the one
        // warning is what plan item 4.8 can log about WHY nothing came.
        return Ok(Extracted {
            transactions: Vec::new(),
            warnings: vec![MBOX_NO_TRANSACTIONS.to_string()],
            annotations: Vec::new(),
        });
    }
}

/// The host: the importers a run consults, in the order they are consulted.
///
/// A built-in host uses [`builtin_importers`] (the three statement readers and
/// the mailbox entry); plan item 4.4b appends the plugin importers it
/// discovers from `phin.toml`.
pub struct Host {
    /// The configured importers, consulted in this order (probe pass first,
    /// extract pass second — order preserved in both).
    pub importers: Vec<Box<dyn Importer>>,
}

/// The built-in importers, in a fixed, deterministic order: bank A first, then
/// bank B, then the GLS Kontokorrent reader of task T14, then the mailbox
/// entry of plan item 4.5 ([`BuiltInMbox`]). The plugin importers of plan item
/// 4.4b are appended by the host that reads the configuration.
pub fn builtin_importers() -> Vec<Box<dyn Importer>> {
    let mut importers: Vec<Box<dyn Importer>> = Vec::new();
    importers.push(Box::new(BuiltInBankA));
    importers.push(Box::new(BuiltInBankB));
    importers.push(Box::new(BuiltInBankGls));
    importers.push(Box::new(BuiltInMbox));
    return importers;
}

// ---------------------------------------------------------------------------
// Plan item 4.4b: plugin importers as external processes
// ---------------------------------------------------------------------------

/// A plugin importer of plan item 4.4b: an external executable spoken to over
/// the JSON-Lines framing of `doc/architecture/plugin-protocol.md`, discovered
/// from the `plugins` key of `phin.toml` (user decision G3,
/// [`exec_importers`]).
///
/// ONE child process per file-run (planning decision 15): [`Importer::probe`]
/// spawns it through [`plugin_proc::start`], writes the `probe` request, and
/// keeps its stdin open; the supporter's [`Importer::extract_transactions`]
/// writes the `extract` request to the SAME child and reads its lines until
/// the `{"event":"end"}` terminator; every exit path kills and reaps it, and
/// the child's own `Drop` (`ProcessHandle`) is the backstop for a child no
/// explicit path reaped. The bounded pump itself lives in
/// [`crate::technical::plugin_proc`] — the ONE plugin-process implementation
/// shared with the analysis host of plan item 5.5 (planning decision 31);
/// all three of its pipes are now pumped CONCURRENTLY (issue #3, fixed by
/// the first T8 task commit), and the timeout is ONE total budget, recorded
/// as the child's deadline the moment [`Importer::probe`] spawns it (issue
/// #4, fixed by the second one).
/// A `probe:false` answer means the plugin never receives an `extract` request.
///
/// The whole conversation with one child is bounded by
/// [`ExecImporter::timeout_secs`] (planning decision 11, default
/// [`DEFAULT_PLUGIN_TIMEOUT_SECS`]): [`plugin_proc::start`] turns it into the
/// child's deadline and every read of the child's channel is bounded by what
/// is LEFT on it, so a plugin that answers one line per just-under-window
/// is cut off at the overall deadline. On expiry the child is killed, reaped,
/// and the run reports a `timed out` failure naming the CONFIGURED window.
/// There is no infinite wait anywhere.
///
/// Decision 16 of `plugin-protocol.md` ("Transactions on the wire"): the CORE
/// computes ids — a transaction line carrying an `id` is accepted and its `id`
/// DISCARDED.
/// `plugin-protocol.md` fixes that `amount` on the wire is an INTEGER of
/// minor units, so the wire rows go through
/// [`crate::domain::transaction::from_stored`] (the store-side constructor
/// that takes the count as-is), deliberately NOT `from_parts`, which would
/// re-scale the minor-unit count (its own INVARIANT).
///
/// A transaction line's `date` must already be the canonical `YYYY-MM-DD`
/// form the wire example of `plugin-protocol.md` prints; a malformed or
/// unusable line is the typed `Failed("invalid line from <name>")` of
/// `plugin-protocol.md` ("Process lifecycle", the invalid-line case). An
/// `annotation` event is decoded into a PENDING annotation (decision D8): its
/// `ref` is empty, its confidence is forced to [`CONF_PENDING`], its id is the
/// mail formula of [`annotation_id`], and a malformed annotation object is the
/// typed `Failed("plugin <name> sent an invalid annotation line")` — the same
/// failure style as an invalid transaction line.
pub struct ExecImporter {
    /// The command line that STARTS the plugin: `argv[0]` is the executable
    /// and the rest are its arguments (the fake plugin tests run
    /// `python3 <script>` this way).
    pub argv: Vec<String>,
    /// The configured path string naming this plugin (`phin.toml`'s
    /// `plugins` entry, e.g. `"./importers/bank-x"`); the `name` a probe
    /// ANSWER carries is only logged, never the identity (task T5 pins it).
    pub name: String,
    /// The ONE overall window, in seconds, of a plugin conversation (the
    /// whole child run, not one read of it); the configured value,
    /// [`DEFAULT_PLUGIN_TIMEOUT_SECS`] for plugins discovered from the
    /// configuration (planning decision 11).
    pub timeout_secs: u64,
    /// The child of the CURRENT file-run, empty between runs (planning
    /// decision 15). The `RefCell` only because the [`Importer`] contract
    /// takes `&self` — single-threaded like the rest of the host.
    child: RefCell<Option<ProcessHandle>>,
}

impl ExecImporter {
    /// Build one plugin importer from its three configured parts; the private
    /// child cell starts empty and lives only during a file-run.
    pub fn new(argv: Vec<String>, name: String, timeout_secs: u64) -> ExecImporter {
        return ExecImporter {
            argv,
            name,
            timeout_secs,
            child: RefCell::new(None),
        };
    }
}

impl Importer for ExecImporter {
    fn name(&self) -> String {
        return self.name.clone();
    }

    fn probe(&self, path: &Path) -> ProbeKind {
        // Decision 15: at most one child per file-run lives here. A leftover
        // from an earlier file (a supporter this instance was never asked to
        // extract from) is reaped BEFORE the next probe, so one probe never
        // holds two children and no file is spawned twice.
        match self.child.borrow_mut().take() {
            None => {}
            Some(mut stale) => {
                let _ = stale.finish();
            }
        }
        let mut process = match plugin_proc::start(&self.argv, &self.name, self.timeout_secs) {
            // The `Importer` contract forbids a failing probe: a plugin that
            // cannot even be started DECLINES, its spawn failure surfacing
            // nowhere (the trait's own rule; the run keeps its other
            // importers).
            Err(_reason) => {
                return ProbeKind::Unsupported;
            }
            Ok(process) => process,
        };
        let request = plugin_request_line("probe", path, KIND_BANK_STATEMENT);
        match process.send(&request) {
            Err(_) => {
                let _ = process.finish();
                return ProbeKind::Unsupported;
            }
            Ok(_) => {}
        }
        match process.read_line() {
            LineRead::Text(text) => {
                match decode_probe_answer(&text) {
                    ProbeAnswer::Supported { kind } => {
                        // The probe response's optional `kind` names the
                        // dialect; an unnamed one falls back to the
                        // configured identity. The CHILD is told that SAME
                        // resolved dialect: `reported_kind` must never stay
                        // empty, or the `extract` request would go out with
                        // `"kind":""` while the host logged a different one.
                        let dialect = if kind.len() > 0 {
                            kind
                        } else {
                            self.name.clone()
                        };
                        process.set_reported(&dialect);
                        *self.child.borrow_mut() = Some(process);
                        return ProbeKind::Dialect(dialect);
                    }
                    // `supported:false`, an `error` line the plugin declines
                    // with, and an undecodable answer all read as
                    // `Unsupported`: the plugin must then NEVER see an
                    // `extract` request (the host only extracts from
                    // supporters, and this instance reaped its child here).
                    ProbeAnswer::NotSupported | ProbeAnswer::Declined | ProbeAnswer::Invalid => {
                        let _ = process.finish();
                        return ProbeKind::Unsupported;
                    }
                }
            }
            // A timed-out, closed, or unreadable probe answer declines — the
            // probe cannot fail — and the child dies on the spot, bounded.
            LineRead::TimedOut | LineRead::Closed | LineRead::Io(_) => {
                let _ = process.finish();
                return ProbeKind::Unsupported;
            }
        }
    }

    fn extract_transactions(&self, path: &Path) -> Result<Extracted, ImportError> {
        // Decision 15: the SAME child that probed this file answers the
        // extract; there is no second spawn for the same file-run, and an
        // extract without a just-probed child has no process to speak to.
        let mut process = match self.child.borrow_mut().take() {
            None => {
                return Err(ImportError::Failed(format!(
                    "plugin importer {} was asked to extract without a supporting probe for this file",
                    self.name
                )));
            }
            Some(process) => process,
        };
        // `plugin-protocol.md`: the `kind` of the extract request is the one
        // the plugin reported in its probe answer.
        let kind = process.take_reported();
        let request = plugin_request_line("extract", path, &kind);
        match process.send(&request) {
            Err(RunError::Io(reason)) => {
                let died = process.finish();
                return Err(plugin_child_failure(
                    &self.name,
                    &format!("its input was closed before the extract request ({reason})"),
                    died,
                ));
            }
            Err(RunError::Closed) => {
                let died = process.finish();
                return Err(plugin_child_failure(
                    &self.name,
                    "its input was closed before the extract request",
                    died,
                ));
            }
            Ok(_) => {}
        }
        let mut transactions: Vec<Transaction> = Vec::new();
        let mut annotations: Vec<Annotation> = Vec::new();
        loop {
            let line = match process.read_line() {
                LineRead::Text(line) => line,
                LineRead::TimedOut => {
                    // Planning decision 11: kill, reap, and name the window.
                    // The number named is the CONFIGURED window, never the
                    // remainder of it, which is what the pinned fake-plugin
                    // test asserts (`fake_plugin_timeout_killed`).
                    // `plugin-protocol.md`, "Process lifecycle": the core ends
                    // the plugin process when the one overall window of that
                    // process runs out; the caller of this host reports the
                    // failure as a warning that names the plugin.
                    let _ = process.finish();
                    return Err(ImportError::Failed(format!(
                        "plugin {} timed out after {} s",
                        self.name,
                        self.timeout_secs.to_string()
                    )));
                }
                // `plugin-protocol.md` ("Process lifecycle"): a plugin that
                // crashes or leaves its stdout early is reported NAMING the
                // plugin.
                LineRead::Closed => {
                    let died = process.finish();
                    return Err(plugin_child_failure(
                        &self.name,
                        "closed its output before the end terminator",
                        died,
                    ));
                }
                LineRead::Io(reason) => {
                    let died = process.finish();
                    return Err(plugin_child_failure(
                        &self.name,
                        &format!("its output could not be read ({reason})"),
                        died,
                    ));
                }
            };
            let held = match parse_plugin_line(&line) {
                None => {
                    let _ = process.finish();
                    return Err(ImportError::Failed(format!(
                        "invalid line from {}",
                        self.name
                    )));
                }
                Some(held) => held,
            };
            match event_text(&held) {
                Some("end") => {
                    break;
                }
                Some("annotation") => {
                    // Decision D8 of Phase 7: an annotation object on the
                    // plugin wire becomes a PENDING annotation — an empty
                    // `ref` at `link::CONF_PENDING`, the id recomputed with the
                    // mail formula — and never a transaction (R002). A
                    // malformed object is the typed failure naming the plugin.
                    match annotation_of_plugin_line(&self.name, &held) {
                        Err(problem) => {
                            let _ = process.finish();
                            return Err(ImportError::Failed(problem));
                        }
                        Ok(built) => annotations.push(built),
                    }
                }
                Some("transactions") => {
                    let built = match transaction_of_plugin_line(&held) {
                        None => {
                            let _ = process.finish();
                            return Err(ImportError::Failed(format!(
                                "invalid line from {}",
                                self.name
                            )));
                        }
                        Some(built) => built,
                    };
                    transactions.push(built);
                }
                Some("error") => {
                    // The versioning section's error line: the event names
                    // the plugin; the core re-names it with the CONFIGURED
                    // name so plan item 4.8 can point at the right plugin.
                    let reported = match held.get("text").and_then(Value::as_str) {
                        None => {
                            format!("error line: [{line}]")
                        }
                        Some(text) => text.to_string(),
                    };
                    let _ = process.finish();
                    return Err(ImportError::Failed(format!(
                        "plugin {} reported: {reported}",
                        self.name
                    )));
                }
                _ => {
                    let _ = process.finish();
                    return Err(ImportError::Failed(format!(
                        "invalid line from {}",
                        self.name
                    )));
                }
            }
        }
        // The file-run ends at its terminator: decision 15 gives the NEXT
        // file a fresh child, so this one is killed and reaped HERE.
        let _ = process.finish();
        return Ok(Extracted {
            transactions,
            warnings: Vec::new(),
            annotations,
        });
    }
}

/// The one request object of the framing as one JSON line,
/// `{"v":1,"cmd":"probe"|"extract","file":...,"kind":...}`
/// (`plugin-protocol.md`, the `probe` and `extract` requests). `serde_json`
/// is used directly — the plugin framing is simpler JSON-Lines, not the
/// core protocol's codec (task T5 pins that).
fn plugin_request_line(cmd: &str, path: &Path, kind: &str) -> String {
    let mut fields = Map::new();
    fields.insert("v".to_string(), Value::from(1));
    fields.insert("cmd".to_string(), Value::from(cmd));
    fields.insert(
        "file".to_string(),
        Value::from(path.to_string_lossy().to_string()),
    );
    fields.insert("kind".to_string(), Value::from(kind));
    match serde_json::to_string(&Value::Object(fields)) {
        Err(_) => {
            return String::new();
        }
        Ok(text) => {
            return text;
        }
    }
}

/// Decode one plugin stdout line to a JSON OBJECT, [`None`] when it is not
/// JSON, not an object, or does not carry the version this build speaks —
/// `plugin-protocol.md` ("versioning"): every line carries an integer `v`,
/// and an absent `v` means `1`. The caller turns a [`None`] into the
/// `Failed("invalid line from <name>")` of `plugin-protocol.md` ("Process
/// lifecycle").
fn parse_plugin_line(text: &str) -> Option<Value> {
    let held = match serde_json::from_str::<Value>(text) {
        Err(_) => {
            return None;
        }
        Ok(held) => held,
    };
    if !held.is_object() {
        return None;
    }
    match held.get("v") {
        None => {}
        Some(version) => {
            if version.as_i64() != Some(1) {
                return None;
            }
        }
    }
    return Some(held);
}

/// The `event` text of a decoded plugin line, [`None`] when there is none.
fn event_text(held: &Value) -> Option<&str> {
    return match held.get("event") {
        None => None,
        Some(value) => value.as_str(),
    };
}

/// What a `probe` answer line of the plugin said.
enum ProbeAnswer {
    /// `supported: true`; the `kind` text names the dialect (empty when the
    /// plugin named none — the field is optional on the wire).
    Supported { kind: String },
    /// `supported: false`.
    NotSupported,
    /// An `error` line: the plugin declines the probe on purpose.
    Declined,
    /// Not a usable `probe` answer at all.
    Invalid,
}

fn decode_probe_answer(text: &str) -> ProbeAnswer {
    let held = match parse_plugin_line(text) {
        None => {
            return ProbeAnswer::Invalid;
        }
        Some(held) => held,
    };
    match event_text(&held) {
        Some("error") => {
            return ProbeAnswer::Declined;
        }
        Some("probe") => {}
        _ => {
            return ProbeAnswer::Invalid;
        }
    }
    match held.get("supported") {
        None => {
            return ProbeAnswer::Invalid;
        }
        Some(answer) => match answer.as_bool() {
            None => {
                return ProbeAnswer::Invalid;
            }
            Some(true) => {}
            Some(false) => {
                return ProbeAnswer::NotSupported;
            }
        },
    }
    match held.get("kind") {
        None => {
            return ProbeAnswer::Supported {
                kind: String::new(),
            };
        }
        Some(value) => match value.as_str() {
            None => {
                return ProbeAnswer::Invalid;
            }
            Some(kind) => {
                return ProbeAnswer::Supported {
                    kind: kind.to_string(),
                };
            }
        },
    }
}

/// Build one transaction from a decoded `transactions` line, the wire object
/// of `plugin-protocol.md` ("Transactions on the wire"): `date` the canonical
/// `YYYY-MM-DD` text, `amount` an INTEGER of minor units, the text fields
/// carried through, and `counterparty` optional (the domain's "empty when
/// unknown"). Deliberately [`from_stored`] and NOT
/// [`crate::domain::transaction::from_parts`]: the wire's integer is already
/// a minor-unit count, and `from_parts` would re-scale it (its own INVARIANT:
/// `money::parse("-3999")` yields `-399900`).
///
/// Decision 16 of `plugin-protocol.md` ("Transactions on the wire", plugins
/// need not send `id`: the core computes the content-hash id): any `id` on the
/// line is DISCARDED and the id set is [`transaction_base_id`] of the built
/// record — the occurrence
/// suffix stays the store's job (plan item 4.8).
fn transaction_of_plugin_line(held: &Value) -> Option<Transaction> {
    let date = match held.get("date") {
        None => {
            return None;
        }
        Some(value) => match value.as_str() {
            None => {
                return None;
            }
            Some(text) => text,
        },
    };
    let amount = match held.get("amount") {
        // An INTEGER of minor units on the wire; a float or a string is an
        // invalid line, never a guess.
        None => {
            return None;
        }
        Some(value) => match value.as_i64() {
            None => {
                return None;
            }
            Some(count) => count,
        },
    };
    let currency = match held.get("currency") {
        None => {
            return None;
        }
        Some(value) => match value.as_str() {
            None => {
                return None;
            }
            Some(text) => text,
        },
    };
    let description = match held.get("description") {
        None => {
            return None;
        }
        Some(value) => match value.as_str() {
            None => {
                return None;
            }
            Some(text) => text,
        },
    };
    let source = match held.get("source") {
        None => {
            return None;
        }
        Some(value) => match value.as_str() {
            None => {
                return None;
            }
            Some(text) => text,
        },
    };
    let counterparty = match held.get("counterparty") {
        None => "",
        Some(value) => match value.as_str() {
            None => {
                return None;
            }
            Some(text) => text,
        },
    };
    let mut built = match from_stored(
        "",
        date,
        amount,
        currency,
        description,
        counterparty,
        source,
    ) {
        Err(_) => {
            return None;
        }
        Ok(built) => built,
    };
    built.id = transaction_base_id(&built);
    return Some(built);
}

/// Build one annotation from a decoded `annotation` line, the wire object of
/// `plugin-protocol.md` ("Mail importers use the same `extract` shape but emit
/// **annotation** objects"): `text` and `source` are required strings, `items`
/// an optional array of strings (absent means NO item, a non-string element is
/// invalid), `confidence` an optional number the core ACCEPTS AND IGNORES — it
/// is read only to reject a `confidence` that is no number at all, because a
/// typo must show up as a failure instead of silently becoming 0.
///
/// Decision D8: the annotation lands PENDING, so the confidence is
/// [`CONF_PENDING`] whatever the plugin wrote, the `ref` stays EMPTY, and the
/// id is the mail formula through [`annotation_id`] — `source` first reduced to
/// the file NAME ([`source_basename`]), exactly as a stored annotation's source
/// column holds it, so the same file read through another path yields the same
/// id. Nothing here links anything: the wire carries no date, amount or
/// counterparty to link on, so `link::auto_link` stays out of this path and the
/// user decides through `confirm-annotation`.
///
/// The [`Err`] text is the pinned typed failure naming the CONFIGURED plugin —
/// the caller wraps it in [`ImportError::Failed`], the same failure style an
/// invalid transaction line gets.
fn annotation_of_plugin_line(name: &str, line: &Value) -> Result<Annotation, String> {
    let refusal = format!("plugin {name} sent an invalid annotation line");
    let text = match line.get("text") {
        None => {
            return Err(refusal);
        }
        Some(value) => match value.as_str() {
            None => {
                return Err(refusal);
            }
            Some(text) => text.to_string(),
        },
    };
    let source = match line.get("source") {
        None => {
            return Err(refusal);
        }
        Some(value) => match value.as_str() {
            None => {
                return Err(refusal);
            }
            Some(source) => source.to_string(),
        },
    };
    // `items` is an optional STRING array; `[]` and an absent key both mean
    // "no item", and no element is ever guessed from a number or an object.
    let items: Vec<String> = match line.get("items") {
        None => Vec::new(),
        Some(value) => match value.as_array() {
            None => {
                return Err(refusal);
            }
            Some(rows) => {
                let mut built: Vec<String> = Vec::new();
                for row in rows {
                    match row.as_str() {
                        None => {
                            return Err(refusal);
                        }
                        Some(item) => built.push(item.to_string()),
                    }
                }
                built
            }
        },
    };
    // Accepted AND IGNORED, and only checked for its TYPE (see the method doc).
    match line.get("confidence") {
        None => {}
        Some(value) => match value.as_f64() {
            None => {
                return Err(refusal);
            }
            Some(_) => {}
        },
    }
    let source = source_basename(&source);
    let id = annotation_id(&source, &text, &items);
    return Ok(Annotation {
        id,
        r#ref: String::new(),
        text,
        items,
        source,
        confidence: CONF_PENDING,
    });
}

/// The typed `Failed` for a plugin child that ended badly: it NAMES the
/// configured plugin (`plugin-protocol.md`, where "Process lifecycle" records
/// a failing plugin by a warning naming it and "Versioning" keeps the plugin's
/// own `error` event logging-only for the core), states what the core
/// observed, and carries the exit status and the plugin's own stderr when the
/// reaping collected them.
fn plugin_child_failure(name: &str, what: &str, died: Summary) -> ImportError {
    let mut text = format!("plugin {name} {what}");
    if died.stderr_text.len() > 0 {
        text.push_str("; the plugin wrote on stderr: ");
        text.push_str(&died.stderr_text);
    }
    match died.status {
        None => {}
        Some(status) => {
            text.push_str("; exit status: ");
            text.push_str(&status.to_string());
        }
    }
    return ImportError::Failed(text);
}

/// The plugin importers a run consults, discovered from the `plugins` key of
/// `<data dir>/phin.toml` (plan item 4.4b, user decision G3); append them to
/// [`builtin_importers`] to get the full configured host. The host of plan
/// item 4.8 assembles that; the two lists keep their order.
///
/// * `plugins = ["./importers/bank-x"]` — one entry per plugin executable
///   (`data-files.md`), RELATIVE paths resolved against the DATA DIRECTORY
///   (`plugin-protocol.md`'s "Process lifecycle" discovers plugins from the
///   configuration; the data directory is the anchor `data-files.md` fixes for
///   data-set file), absolute paths kept as given.
/// * The importer NAME is the CONFIGURED path string (task T5 pins it; the
///   `name` a probe response carries is logging only).
/// * A malformed `plugins` key is the typed [`ConfigIssue::PluginsNotStrings`]
///   of [`plugins_from_config`], handed out unchanged with an empty importer
///   list — no plugin is started on a half-read list, and a missing key or
///   file is simply the plugin-less run of `plugin-protocol.md` ("Process
///   lifecycle").
/// * A configured entry whose executable does NOT exist is the typed
///   [`ConfigIssue::PluginNotFound`] naming the configured path, and no
///   importer is built for it (a DIRECTORY entry too — the shared
///   [`plugin_program_issue`] check of [`crate::technical::transport_cfg`]
///   pins that reading).
///   An entry that EXISTS but carries NO executable bit is the typed
///   [`ConfigIssue::PluginNotExecutable`] (upstream issue #2, planning
///   decision 29 — on unix the mode's `0o111` bits are tested; other targets
///   stay existence-only, documented there). `plugin-protocol.md` ("Process
///   lifecycle") requires a plugin to be executable; reporting it at
///   discovery is the only way it becomes visible at all, since the
///   [`Importer`] probe contract forbids a
///   failing probe — an unspawnable plugin would otherwise silently decline
///   every file forever.
///   Entries that PASS that check stay importers even when they cannot be
///   started, so one broken path never costs the run the other plugins.
/// * The timeout is [`DEFAULT_PLUGIN_TIMEOUT_SECS`] (planning decision 11).
pub fn exec_importers(data_dir: &Path) -> (Vec<Box<dyn Importer>>, Vec<ConfigIssue>) {
    let (paths, issues) = plugins_from_config(data_dir);
    if issues.len() > 0 {
        return (Vec::<Box<dyn Importer>>::new(), issues);
    }
    let mut importers: Vec<Box<dyn Importer>> = Vec::new();
    let mut complaints: Vec<ConfigIssue> = Vec::new();
    for configured in paths {
        // The resolved executable is CHECKED HERE, at discovery time, through
        // the ONE shared check of [`transport_cfg`]: a typo in `plugins` must
        // show up as the typed `PluginNotFound`, and an entry that exists but
        // is not executable as the typed `PluginNotExecutable` (upstream
        // issue #2) — never as a plugin that quietly supports nothing.
        match plugin_program_issue(&configured, data_dir) {
            None => {
                importers.push(Box::new(exec_importer_for(&configured, data_dir)));
            }
            Some(issue) => {
                complaints.push(issue);
            }
        }
    }
    return (importers, complaints);
}

/// The [`ExecImporter`] one `plugins` entry of `phin.toml` describes: argv and
/// timeout wired exactly as a run needs them (the split of the resolution and
/// the wiring from the discovery loop of [`exec_importers`] exists so a test
/// can assert THIS, not just the constant next to it).
///
/// * `argv` is ONE element, the resolved executable path
///   ([`plugin_program_path`]); a plugin taking arguments is configured as a
///   shell wrapper, per `data-files.md`.
/// * `name` is the CONFIGURED path string verbatim (task T5 pins it).
/// * `timeout_secs` is [`DEFAULT_PLUGIN_TIMEOUT_SECS`] (planning decision 11,
///   `plugin-protocol.md`'s "Process lifecycle": the one overall window of a
///   plugin process).
fn exec_importer_for(configured: &str, data_dir: &Path) -> ExecImporter {
    return ExecImporter::new(
        vec![plugin_program_path(configured, data_dir)],
        configured.to_string(),
        DEFAULT_PLUGIN_TIMEOUT_SECS,
    );
}

/// What one file produced across the whole host run.
///
/// Carries no protocol knowledge: plan item 4.8 turns it into events and into
/// the `result` payload of `doc/architecture/core-protocol.md`.
///
/// No `PartialEq`: `crate::domain::annotation::Annotation` has no equality of
/// its own, and the annotations of a run are kept to be appended, not to be
/// compared.
#[derive(Debug)]
pub struct FileOutcome {
    /// `(importer name, dialect)` of every importer that accepted the file, in
    /// the order the host probed them.
    pub accepted_by: Vec<(String, String)>,
    /// The transactions of all supporters merged in host order (a file claimed
    /// by two importers yields both extractions; duplicates are the store's
    /// problem, not the host's).
    pub transactions: Vec<Transaction>,
    /// Every warning of every supporter, in host order.
    pub warnings: Vec<String>,
    /// The annotations of every supporter in host order, WITHOUT dedup —
    /// dedup is the store's job (`store_sidefiles::append_annotation` skips a
    /// base id it knows, and a re-import then appends nothing a second time).
    pub annotations: Vec<Annotation>,
    /// `(importer name, reason)` for every supporter whose extraction failed;
    /// the run continued regardless.
    pub failed: Vec<(String, ImportError)>,
}

/// Run the whole host over one file: probe every importer, then extract from
/// the supporters.
///
/// Probes everything in `host.importers` order and NEVER extracts from an
/// importer that said `Unsupported`; extracts from every supporter in the same
/// order, recording a failure in [`FileOutcome::failed`] instead of aborting the
/// run, so one broken importer cannot cost the other ones their transactions
/// (`doc/architecture/plugin-protocol.md`, "a failing importer must not break
/// the whole run"). Emits nothing: the caller decides what the wire looks like.
pub fn import_file(host: &Host, path: &Path) -> FileOutcome {
    // Pass one: probe. Every importer is asked, even when an earlier one
    // already claimed the file, because two importers may both handle it.
    let mut accepted_by: Vec<(String, String)> = Vec::new();
    let mut supporters: Vec<&dyn Importer> = Vec::new();
    for importer in &host.importers {
        match importer.probe(path) {
            ProbeKind::Unsupported => {}
            ProbeKind::Dialect(dialect) => {
                accepted_by.push((importer.name(), dialect));
                supporters.push(importer.as_ref());
            }
        }
    }

    // Pass two: extract from the supporters only, in probe order.
    let mut transactions: Vec<Transaction> = Vec::new();
    let mut warnings: Vec<String> = Vec::new();
    let mut annotations: Vec<Annotation> = Vec::new();
    let mut failed: Vec<(String, ImportError)> = Vec::new();
    for index in 0..supporters.len() {
        let importer = supporters[index];
        match importer.extract_transactions(path) {
            Err(reason) => {
                failed.push((importer.name(), reason));
            }
            Ok(got) => {
                transactions.extend(got.transactions);
                warnings.extend(got.warnings);
                // The annotations of the supporters simply CONCATENATE in host
                // order: two supporters of one file may well name the same
                // annotation, and WHICH of the two rows survives is the store's
                // last-wins rule, not a choice of this host.
                annotations.extend(got.annotations);
            }
        }
    }

    return FileOutcome {
        accepted_by,
        transactions,
        warnings,
        annotations,
        failed,
    };
}

/// The `source` provenance an import run stores for a file: the file NAME, never
/// the path it was read through ([`crate::technical::id::source_basename`]), so
/// re-importing a statement from another directory lands on the same id.
fn import_source(path: &Path) -> String {
    return source_basename(&path.to_string_lossy());
}

/// Map a PDF plumbing failure onto the host's own error type.
///
/// A missing converter is [`ImportError::ConverterMissing`] — typed, not a
/// string (amendment A4), because plan item 4.8 must emit the
/// `converter-missing` error code of `doc/architecture/core-protocol.md` by
/// matching the variant. The probe pass swallowed that failure on purpose
/// (every importer answered `Unsupported` for a file it could not read), so
/// the extract pass is the one place it surfaces.
fn import_error_of(reason: PdfTextError) -> ImportError {
    return match reason {
        PdfTextError::ToolMissing => ImportError::ConverterMissing,
        PdfTextError::Io(text) => ImportError::Unreadable(text),
        PdfTextError::Failed(text) => ImportError::Failed(text),
    };
}

/// Re-shape a parser report into [`Extracted`]: the warnings become the plain
/// text a `log` event carries, prefixed with the line they belong to.
fn extracted_of(report: ParseReport) -> Extracted {
    let mut warnings: Vec<String> = Vec::new();
    for warning in report.warnings {
        warnings.push(format!("line {}: {}", warning.line, warning.text));
    }
    return Extracted {
        transactions: report.transactions,
        warnings,
        annotations: Vec::new(),
    };
}

/// Cheap-first probe of a PDF-ish file: reject anything that is not a PDF
/// without reading it, then decide the FIRST extracted line with `matches`
/// (where the statement header of every layout sits), answering `dialect`
/// when it accepts. The matcher is the importer's OWN marker decision — the
/// GLS built-in passes the letter-spacing-tolerant matcher of its reader
/// module (task T16), the two siblings their plain `contains`.
///
/// Any read failure — no `pdftotext`, an unreadable file, a file that is not a
/// PDF at all — is [`ProbeKind::Unsupported`], never a panic: a probe that
/// cannot tell must simply decline, and the failure surfaces through the
/// extract call of an importer that does claim the file.
fn probe_pdf_marker(path: &Path, dialect: &str, matches: &dyn Fn(&str) -> bool) -> ProbeKind {
    if !extension_is(path, "pdf") {
        return ProbeKind::Unsupported;
    }
    let text = match extract_text(path) {
        Err(_) => {
            return ProbeKind::Unsupported;
        }
        Ok(text) => text,
    };
    let first_line = match text.lines().next() {
        None => {
            return ProbeKind::Unsupported;
        }
        Some(line) => line,
    };
    if matches(first_line) {
        return ProbeKind::Dialect(dialect.to_string());
    }
    return ProbeKind::Unsupported;
}

/// True when `path` has the extension `expected`, compared case-insensitively
/// (`None.pdf`, `a.PDF`, `statement.pdf` all match `pdf`; `a.txt` does not).
fn extension_is(path: &Path, expected: &str) -> bool {
    return match path.extension() {
        None => false,
        Some(extension) => extension.to_string_lossy().to_ascii_lowercase() == expected,
    };
}

/// True when `path` names a readable file whose first bytes are the mbox
/// separator [`mbox::SEPARATOR`] — the content half of the extension-less
/// probe of [`BuiltInMbox`]. Every failure (missing, a directory,
/// unreadable, shorter than the separator) declines: the probe cannot fail.
fn starts_with_mbox_separator(path: &Path) -> bool {
    let mut file = match std::fs::File::open(path) {
        Ok(opened) => opened,
        Err(_) => return false,
    };
    let mut head = [0u8; mbox::SEPARATOR.len()];
    return match file.read_exact(&mut head) {
        Ok(()) => head == mbox::SEPARATOR.as_bytes(),
        Err(_) => false,
    };
}

/// Locate `testdata/` relative to the test's working directory.
///
/// Copied from the same pattern `crate::technical::id`,
/// `crate::technical::pdf_text` and the two parsers use (and kept private to
/// this module): `cargo test` runs the test binary with the package root
/// (`core/`) as its working directory, so the fixture directory sits one level
/// up, and the search walks up the parents trying only `testdata` per directory.
#[cfg(test)]
fn find_testdata_dir() -> std::path::PathBuf {
    let start = std::env::current_dir().unwrap_or(std::path::PathBuf::new());
    let mut dir = start;
    loop {
        let candidate = dir.join("testdata");
        if candidate.is_dir() {
            return candidate;
        }
        match dir.parent() {
            None => {
                panic!(
                    "importer_host tests cannot find testdata relative to the test's working directory"
                );
            }
            Some(parent) => {
                dir = parent.to_path_buf();
            }
        }
    }
}

/// The SCRATCH PARENT of THIS module: MODULE-PRIVATE, following the pattern of
/// `test-scratch-pdf-text` and friends, so no test's cleanup can delete another
/// module's scratch tree. Never the shared `test-scratch` parent.
#[cfg(test)]
const SCRATCH_PARENT: &str = "test-scratch-importer-host";

/// The scratch ROOT of one test PROCESS: `test-scratch-importer-host
/// /p<process id>`. The module-private parent alone is NOT collision-proof:
/// `cargo test` runs the test binary with the PACKAGE directory as its
/// working directory, so TWO concurrent `cargo test` runs of this workspace
/// (GitHub issue #11) read and write the SAME `test-scratch-importer-host
/// /<sub>`; the PROCESS ID segment is what no other run can name. It sits
/// BELOW the module's own parent, so the module-private-parent rule and the
/// hygiene gate both hold.
#[cfg(test)]
fn scratch_root() -> std::path::PathBuf {
    return std::path::PathBuf::from(SCRATCH_PARENT).join(format!("p{}", std::process::id()));
}

/// The scratch MACHINERY of this module — its OWN copy, like every other
/// module's, so no module's test setup depends on another module's file: a
/// DEAD-PID SWEEP of the scratch parent plus a creation that is ROBUST and,
/// if it cannot be made robust, FAILS LOUD. Both exist because of the flake
/// the cycle-2 review reproduced under genuinely concurrent
/// `cargo test --workspace` runs of GitHub issue #11.

/// How many times [`create_scratch_dir`] tries to build its directory, and
/// how many milliseconds it waits between two attempts. The retry SHAPE is
/// the one `transport_cfg.rs`'s `scratch_dir` proved against the
/// parent-level race of the review of plan item 3.6b; the VERIFICATION of
/// the leaf after every attempt and the fail-loud at the end are what the
/// cycle-2 review of GitHub issue #11 added. FIVE attempts BOUND the loop
/// so a genuine failure cannot spin, and the sleep sits ONLY between two
/// attempts.
#[cfg(test)]
const SCRATCH_CREATE_ATTEMPTS: u64 = 5;

/// Milliseconds [`create_scratch_dir`] waits before it retries.
#[cfg(test)]
const SCRATCH_CREATE_SLEEP_MS: u64 = 20;

/// Sweep this module's scratch PARENT down to the `p<pid>` segments of
/// processes that are GONE (GitHub issue #11, cycle-2 review). A run that
/// crashed or was killed never runs its own cleanup, so its whole segment
/// stays below the parent forever and the hygiene gate (`find . -name
/// 'test-scratch*'` reads EMPTY) remains broken until someone deletes the
/// residue by hand. The sweep therefore runs at the entry of EVERY creation
/// of this module. It removes NOTHING but an entry whose WHOLE name is
/// `p<digits>` whose `/proc/<pid>` entry is gone — read IMMEDIATELY before
/// the removal, so the segment of a LIVE process (another concurrent
/// `cargo test` run of this workspace, or this very process's own segment)
/// is never reachable. If `/proc` cannot be read at all, liveness cannot be
/// told and the sweep does NOTHING rather than guess.
#[cfg(test)]
fn sweep_dead_scratch_segments() {
    match std::fs::metadata("/proc") {
        Err(_) => return,
        Ok(_) => {}
    }
    let siblings: Vec<std::path::PathBuf> =
        match std::fs::read_dir(std::path::PathBuf::from(SCRATCH_PARENT)) {
            Err(_) => return,
            Ok(entries) => {
                let mut paths = Vec::<std::path::PathBuf>::new();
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
        // ONLY the whole name `p<digits>` is a candidate: a stray file
        // or the name of an older layout in this parent is left exactly
        // where it is.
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
        // `/proc/<pid>` read again IMMEDIATELY before the removal: only a
        // pid with NO entry ANY MORE counts as dead. The window in
        // which the kernel hands that exact pid NUMBER to a new process
        // between this check and the removal cannot be closed from user
        // space and is inherited by any pid-based sweep on Linux — which
        // is exactly why this sweep is a HYGIENE mechanism (reclaiming
        // crash residue) and NEVER something a test's correctness
        // depends on.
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

/// Create `dir` TOGETHER WITH every missing segment above it, VERIFY the
/// leaf after every attempt, retry BOUNDED, and FAIL LOUD if it never
/// appears — the fix of the reproduced cycle-2 flake of GitHub issue #11. A
/// SIBLING test's cleanup does an EMPTY-CHECK-then-remove of the
/// TRANSIENTLY EMPTY `p<pid>` root (and then of the parent) while this test
/// sits INSIDE `create_dir_all`, so the segment under our feet vanishes
/// mid-call and the child creation dies with ENOENT. The swallowed
/// `Err(_) => {}` of the creation helper turned that into the failure the
/// reviewer saw: the test RAN WITH NO DIRECTORY AT ALL and failed its own
/// read-back. `create_dir_all` RECREATES the missing segments, so ONE MORE
/// ATTEMPT succeeds; at most [`SCRATCH_CREATE_ATTEMPTS`] attempts BOUND the
/// loop, [`SCRATCH_CREATE_SLEEP_MS`] milliseconds separate them, the leaf is
/// CHECKED after every attempt, and a leaf still missing at the end PANICS
/// naming the directory — so no test of this module can run against a
/// scratch directory that is not there.
#[cfg(test)]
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
        "cannot create the importer_host test scratch directory after {SCRATCH_CREATE_ATTEMPTS} attempts: {}",
        dir.display()
    );
}

/// The pure statement parser the in-memory stub importers of these tests wrap:
/// the stubs hand out a fixed text so they never need a readable file.
#[cfg(test)]
use crate::technical::parse_bank_a::parse_bank_a_text;

/// A statement text small enough to inline, in the layout of fixture bank A.
#[cfg(test)]
const STUB_STATEMENT: &str = "Bank A AG -- Stub Statement\n\
                              Date     Description         Amount (EUR)\n\
                              03.01.2024 REWE MARKT 12     -39,99 EUR\n";

/// An importer that claims every file and then fails its extraction.
#[cfg(test)]
struct FailImporter;

#[cfg(test)]
impl Importer for FailImporter {
    fn name(&self) -> String {
        return "fail-importer".to_string();
    }
    fn probe(&self, _path: &Path) -> ProbeKind {
        return ProbeKind::Dialect("broken".to_string());
    }
    fn extract_transactions(&self, _path: &Path) -> Result<Extracted, ImportError> {
        return Err(ImportError::Failed(
            "this importer always fails".to_string(),
        ));
    }
}

/// An in-memory importer with a fixed name, dialect and statement text: it
/// neither reads the file it is given nor touches the file system.
#[cfg(test)]
struct StubImporter {
    importer_name: &'static str,
    dialect: &'static str,
    text: &'static str,
}

#[cfg(test)]
impl Importer for StubImporter {
    fn name(&self) -> String {
        return self.importer_name.to_string();
    }
    fn probe(&self, _path: &Path) -> ProbeKind {
        return ProbeKind::Dialect(self.dialect.to_string());
    }
    fn extract_transactions(&self, path: &Path) -> Result<Extracted, ImportError> {
        let source = source_basename(&path.to_string_lossy());
        let report = parse_bank_a_text(self.text, &source);
        let mut warnings: Vec<String> = Vec::new();
        for warning in report.warnings {
            warnings.push(format!("line {}: {}", warning.line, warning.text));
        }
        return Ok(Extracted {
            transactions: report.transactions,
            warnings,
            annotations: Vec::new(),
        });
    }
}

/// An importer that declines every file but counts any extraction attempt, so
/// a test can assert that the host never asks a declining importer to extract.
#[cfg(test)]
struct DecliningImporter {
    extracts: std::rc::Rc<std::cell::Cell<usize>>,
}

#[cfg(test)]
impl Importer for DecliningImporter {
    fn name(&self) -> String {
        return "declining-importer".to_string();
    }
    fn probe(&self, _path: &Path) -> ProbeKind {
        return ProbeKind::Unsupported;
    }
    fn extract_transactions(&self, _path: &Path) -> Result<Extracted, ImportError> {
        self.extracts.set(self.extracts.get() + 1);
        return Ok(Extracted {
            transactions: Vec::new(),
            warnings: Vec::new(),
            annotations: Vec::new(),
        });
    }
}

/// An importer handing out ONE annotation that names itself and NO
/// transaction: the shape a plugin `annotation` event decodes to, so a test can
/// see the ORDER the supporters' annotations arrive in (and assert R002: an
/// annotation source contributes no transaction).
#[cfg(test)]
struct AnnotatingImporter {
    importer_name: &'static str,
}

#[cfg(test)]
impl Importer for AnnotatingImporter {
    fn name(&self) -> String {
        return self.importer_name.to_string();
    }
    fn probe(&self, _path: &Path) -> ProbeKind {
        return ProbeKind::Dialect("annotating".to_string());
    }
    fn extract_transactions(&self, path: &Path) -> Result<Extracted, ImportError> {
        let source = source_basename(&path.to_string_lossy());
        let text = format!("annotation of {}", self.importer_name);
        let items: Vec<String> = vec![format!("item of {}", self.importer_name)];
        let id = crate::technical::mail_annotate::annotation_id(&source, &text, &items);
        return Ok(Extracted {
            transactions: Vec::new(),
            warnings: Vec::new(),
            annotations: vec![Annotation {
                id,
                r#ref: String::new(),
                text,
                items,
                source,
                confidence: CONF_PENDING,
            }],
        });
    }
}

/// Write one scratch file below a module-private scratch directory and return
/// its path.
#[cfg(test)]
fn scratch_file(sub: &str, name: &str, bytes: &[u8]) -> std::path::PathBuf {
    let dir = scratch_root().join(sub);
    create_scratch_dir(&dir);
    let path = dir.join(name);
    match std::fs::write(&path, bytes) {
        Err(reason) => {
            panic!("cannot write the scratch file {}: {reason}", path.display());
        }
        Ok(_) => {}
    }
    return path;
}

/// Remove one test's own scratch sub-directory, then try the (module-private)
/// scratch parent; the parent removal simply fails while another test of this
/// module still has a sub-directory in it.
#[cfg(test)]
fn remove_scratch(sub: &str) {
    let dir = scratch_root().join(sub);
    match std::fs::remove_dir_all(&dir) {
        Err(_) => {}
        Ok(_) => {}
    }
    // The process segment first, then the module's own EMPTY parent: both
    // best effort (a sibling test of this module still running keeps them
    // non-empty, so the removal is simply REFUSED).
    match std::fs::remove_dir(scratch_root()) {
        Err(_) => {}
        Ok(_) => {}
    }
    match std::fs::remove_dir(std::path::PathBuf::from(SCRATCH_PARENT)) {
        Err(_) => {}
        Ok(_) => {}
    }
}

#[test]
fn bank_a_file_picked_by_bank_a_only() {
    let host = Host {
        importers: builtin_importers(),
    };
    let path = find_testdata_dir().join("bank_a.pdf");
    let outcome = import_file(&host, &path);

    // Exactly the bank A built-in accepted it, with the bank A dialect.
    let accepted: Vec<(String, String)> = outcome.accepted_by.clone();
    assert!(
        accepted == [("built-in-bank-a".to_string(), "bank_a".to_string())],
        "accepted_by: {accepted:?}"
    );
    for (name, _) in &outcome.accepted_by {
        assert!(
            name != NAME_BUILT_IN_BANK_B,
            "the bank B built-in must not claim a bank A file: {name}"
        );
    }

    // The six rows of the fixture came out of the built-in, with provenance and
    // empty counterparty as the parsers of plan items 4.2/4.3 store them.
    assert!(
        outcome.failed.is_empty(),
        "no built-in may fail on the fixture: {:?}",
        outcome.failed
    );
    assert!(
        outcome.warnings.is_empty(),
        "the fixture is clean, warnings: {:?}",
        outcome.warnings
    );
    assert!(
        outcome.transactions.len() == 6,
        "expected six rows, got {:?}",
        outcome.transactions
    );
    let amounts: Vec<i64> = outcome
        .transactions
        .iter()
        .map(|row| row.money.amount)
        .collect();
    assert!(
        amounts == [-3999, -5990, 42000, -1847, -123456, -12990],
        "amounts: {amounts:?}"
    );
    for row in &outcome.transactions {
        assert!(
            row.source == "bank_a.pdf",
            "source must be the file name: {:?}",
            row.source
        );
        assert!(
            row.counterparty == *"",
            "counterparty stays empty in Phase 4: {:?}",
            row
        );
    }
}

#[test]
fn bank_b_file_picked_by_bank_b_only() {
    // Each built-in accepts ONLY its own content marker: bank A's built-in
    // answers `Unsupported` for a bank B statement (decision 13).
    let host = Host {
        importers: builtin_importers(),
    };
    let path = find_testdata_dir().join("bank_b1.pdf");
    let outcome = import_file(&host, &path);

    let accepted: Vec<(String, String)> = outcome.accepted_by.clone();
    assert!(
        accepted == [("built-in-bank-b".to_string(), "bank_b".to_string())],
        "accepted_by: {accepted:?}"
    );
    assert!(
        outcome.failed.is_empty(),
        "no built-in may fail on the fixture: {:?}",
        outcome.failed
    );
    assert!(
        outcome.warnings.is_empty(),
        "the fixture is clean, warnings: {:?}",
        outcome.warnings
    );
    assert!(
        outcome.transactions.len() == 4,
        "expected four rows, got {:?}",
        outcome.transactions
    );
    let amounts: Vec<i64> = outcome
        .transactions
        .iter()
        .map(|row| row.money.amount)
        .collect();
    assert!(
        amounts == [-8990, -2500, 85000, -3456],
        "amounts: {amounts:?}"
    );
    assert!(outcome.transactions[1].description == "TAXI AIRPORT; NIGHT");
}

#[test]
fn broken_importer_does_not_break_run() {
    // A supporter that always fails is recorded by name; the other supporter's
    // transactions survive regardless ("a failing importer must not break the
    // whole run", doc/architecture/plugin-protocol.md).
    let host = Host {
        importers: vec![
            Box::new(StubImporter {
                importer_name: "stub-importer",
                dialect: "stub",
                text: STUB_STATEMENT,
            }),
            Box::new(FailImporter),
        ],
    };
    let path = std::path::Path::new("nothing-is-read-by-the-stubs.stub");
    let outcome = import_file(&host, &path);

    assert!(
        outcome.failed.len() == 1,
        "exactly one failure expected, got {:?}",
        outcome.failed
    );
    assert!(
        outcome.failed[0].0 == *"fail-importer",
        "the failure must name the importer: {:?}",
        outcome.failed[0]
    );
    assert!(outcome.failed[0].1 == ImportError::Failed("this importer always fails".to_string()));
    assert!(
        outcome.transactions.len() == 1,
        "the healthy importer's rows survive: {:?}",
        outcome.transactions
    );
    assert!(outcome.transactions[0].money.amount == -3999);
    let accepted: Vec<(String, String)> = outcome.accepted_by.clone();
    assert!(
        accepted
            == [
                ("stub-importer".to_string(), "stub".to_string()),
                ("fail-importer".to_string(), "broken".to_string()),
            ],
        "accepted_by: {accepted:?}"
    );
}

#[test]
fn probe_false_never_extract() {
    // The probe pass decides who extracts; an importer that answers
    // `Unsupported` must not be asked, not even once.
    let extracts = std::rc::Rc::new(std::cell::Cell::<usize>::new(0));
    let host = Host {
        importers: vec![
            Box::new(DecliningImporter {
                extracts: extracts.clone(),
            }),
            Box::new(StubImporter {
                importer_name: "stub-importer",
                dialect: "stub",
                text: STUB_STATEMENT,
            }),
        ],
    };
    let path = std::path::Path::new("nothing-is-read-by-the-stubs.stub");
    let outcome = import_file(&host, &path);

    assert!(
        extracts.get() == 0,
        "a declining importer must never extract, attempts: {}",
        extracts.get()
    );
    assert!(
        outcome.accepted_by.len() == 1,
        "only the stub accepts: {:?}",
        outcome.accepted_by
    );
    assert!(outcome.transactions.len() == 1);
}

#[test]
fn builtin_importers_order_is_stable() {
    let importers = builtin_importers();
    let names: Vec<String> = importers.iter().map(|importer| importer.name()).collect();
    // The GLS Kontokorrent reader of task T14 sits in this list right after the
    // two fixture-bank statement readers, and the mailbox importer of plan item
    // 4.5 right after them all; the order is what makes runs deterministic.
    assert!(
        names
            == [
                NAME_BUILT_IN_BANK_A.to_string(),
                NAME_BUILT_IN_BANK_B.to_string(),
                NAME_BUILT_IN_BANK_GLS.to_string(),
                NAME_BUILT_IN_MBOX.to_string(),
            ],
        "names: {names:?}"
    );
}

#[test]
fn gls_file_picked_by_gls_only() {
    // The GLS fixture through the WHOLE built-in host: exactly the GLS
    // built-in accepts it, the other two statement readers stay silent, and
    // the eleven good rows of the fixture survive alongside the one fixture
    // warning (the `FOO,BAR` row, pinned by name in `parse_bank_gls`).
    let host = Host {
        importers: builtin_importers(),
    };
    let path = find_testdata_dir().join("gls.pdf");
    let outcome = import_file(&host, &path);

    let accepted: Vec<(String, String)> = outcome.accepted_by.clone();
    assert!(
        accepted
            == [(
                NAME_BUILT_IN_BANK_GLS.to_string(),
                DIALECT_BANK_GLS.to_string()
            ),],
        "accepted_by: {accepted:?}"
    );
    assert!(
        outcome.failed.is_empty(),
        "no built-in may fail on the fixture: {:?}",
        outcome.failed
    );
    assert!(
        outcome.warnings.len() == 1 && outcome.warnings[0].contains("FOO,BAR"),
        "the one fixture warning, named by line: {:?}",
        outcome.warnings
    );
    assert!(
        outcome.transactions.len() == 11,
        "expected eleven rows, got {:?}",
        outcome.transactions.len()
    );
    for row in &outcome.transactions {
        assert!(
            row.source == "gls.pdf",
            "source must be the file name: {:?}",
            row.source
        );
        assert!(
            row.counterparty == *"",
            "counterparty stays empty in Phase 4: {:?}",
            row
        );
    }
}

#[test]
fn gls_lifecycle_into_scratch_store_adds_exactly_eleven() {
    // The lifecycle check of task T14: extract `testdata/gls.pdf` through the
    // host, append every row into a scratch store's text with the store's OWN
    // append, and read back — exactly ELEVEN added rows, income/expense signs
    // as the statement prints them, the December-in-January year rolls landed,
    // the wrapped description joined with single spaces, and the one warning
    // named by line. A second append pass skips every candidate (idempotence).
    let host = Host {
        importers: builtin_importers(),
    };
    let path = find_testdata_dir().join("gls.pdf");
    let outcome = import_file(&host, &path);
    assert!(
        outcome.transactions.len() == 11,
        "host first: {:?}",
        outcome.transactions.len()
    );

    let mut text = String::new();
    let mut added = 0;
    for row in &outcome.transactions {
        match crate::technical::store_transactions::append(&text, row) {
            Err(reason) => {
                panic!("the store must accept the GLS row {row:?}: {reason:?}");
            }
            Ok((next, outcome_append)) => {
                text = next;
                match outcome_append {
                    crate::technical::store_transactions::AppendOutcome::Appended => {
                        added += 1;
                    }
                    crate::technical::store_transactions::AppendOutcome::Skipped => {}
                }
            }
        }
    }
    assert!(added == 11, "the store added {added}, expected exactly 11");

    // Idempotence: re-appending the SAME rows adds nothing a second time.
    let mut second = 0;
    for row in &outcome.transactions {
        match crate::technical::store_transactions::append(&text, row) {
            Err(reason) => {
                panic!("the store must accept the GLS row a second time: {reason:?}");
            }
            Ok((next, outcome_append)) => {
                text = next;
                match outcome_append {
                    crate::technical::store_transactions::AppendOutcome::Appended => {
                        second += 1;
                    }
                    crate::technical::store_transactions::AppendOutcome::Skipped => {}
                }
            }
        }
    }
    assert!(second == 0, "a second pass must add nothing, got {second}");

    let (rows, errors) = crate::technical::store_transactions::read(&text);
    assert!(
        errors.is_empty(),
        "the store text must read clean: {errors:?}"
    );
    assert!(
        rows.len() == 11,
        "the store holds {} rows, expected 11",
        rows.len()
    );

    let mut income = 0;
    let mut expense = 0;
    for row in &rows {
        if row.money.amount > 0 {
            income += 1;
        } else {
            expense += 1;
        }
    }
    assert!(
        income == 4 && expense == 7,
        "income {income}, expense {expense}"
    );

    // The year rolls and the joined description, read back from the store.
    let dates: Vec<String> = rows.iter().map(|row| row.date.to_string()).collect();
    assert!(
        dates
            == [
                "2024-12-03",
                "2024-12-05",
                "2024-12-15",
                "2025-01-02",
                "2025-01-06",
                "2025-01-10",
                "2025-01-15",
                "2025-01-24",
                "2025-01-26",
                "2025-01-28",
                "2025-01-29",
            ],
        "dates: {dates:?}"
    );
    let mut joined_wrap = 0;
    for row in &rows {
        if row.description
            == "Überweisungsauftrag PN:0815 Eink auf bei Fixshop Hobbly GmbH ZWECK SPENDE E.V."
        {
            joined_wrap += 1;
        }
    }
    assert!(
        joined_wrap == 1,
        "the mid-word wrapped description must join with single spaces"
    );

    // The warning named by line reached the host's text channel (a `log` event
    // of plan item 4.8 carries exactly this string).
    assert!(
        outcome.warnings.len() == 1 && outcome.warnings[0].starts_with("line "),
        "warnings: {:?}",
        outcome.warnings
    );
}

#[test]
fn three_statement_markers_exclude_each_other_by_content() {
    // Task T14's marker tests, all three ways: the bank A and bank B built-ins
    // answer `Unsupported` for the GLS fixture, the GLS built-in answers
    // `Unsupported` for the bank A and bank B fixtures, and it claims its own
    // fixture and nothing else. A GLS statement renamed to a bank-ish name is
    // still the GLS built-in's file (decision 13: content, not name).
    let bank_a = BuiltInBankA;
    let bank_b = BuiltInBankB;
    let gls = BuiltInBankGls;

    let gls_path = find_testdata_dir().join("gls.pdf");
    assert!(
        bank_a.probe(&gls_path) == ProbeKind::Unsupported,
        "the bank A built-in must not claim the GLS fixture"
    );
    assert!(
        bank_b.probe(&gls_path) == ProbeKind::Unsupported,
        "the bank B built-in must not claim the GLS fixture"
    );
    assert!(
        gls.probe(&gls_path) == ProbeKind::Dialect(DIALECT_BANK_GLS.to_string()),
        "the GLS built-in claims its own fixture"
    );

    for name in ["bank_a.pdf", "bank_b1.pdf", "bank_b2.pdf"].iter() {
        let path = find_testdata_dir().join(name);
        assert!(
            gls.probe(&path) == ProbeKind::Unsupported,
            "the GLS built-in must not claim the fixture {name}"
        );
    }

    let renamed_bytes = match std::fs::read(find_testdata_dir().join("gls.pdf")) {
        Err(reason) => {
            panic!("the fixture gls.pdf must be readable for the probe test: {reason}");
        }
        Ok(held) => held,
    };
    let renamed = scratch_file("markers", "GLS statement Kopie.pdf", &renamed_bytes);
    assert!(
        gls.probe(&renamed) == ProbeKind::Dialect(DIALECT_BANK_GLS.to_string()),
        "the marker decides, not the name"
    );
    remove_scratch("markers");
}

#[test]
fn letter_spaced_gls_marker_is_claimed_only_by_the_gls_builtin() {
    // Task T16's pinned three-way exclusion UNDER normalization: the
    // letter-spaced GLS fixture (`testdata/gls_spaced.pdf`, its header words
    // printed `G LS G e m e in s c h a f ts b a n k e G`-style) is claimed
    // ONLY by the GLS built-in — the bank A and bank B probes (plain
    // `contains`, never normalized) must NOT overreach into it, and the GLS
    // letter-spacing-tolerant probe must still decline the bank A and bank B
    // fixtures.
    let bank_a = BuiltInBankA;
    let bank_b = BuiltInBankB;
    let gls = BuiltInBankGls;

    let spaced = find_testdata_dir().join("gls_spaced.pdf");
    assert!(
        gls.probe(&spaced) == ProbeKind::Dialect(DIALECT_BANK_GLS.to_string()),
        "the GLS built-in claims its letter-spaced fixture"
    );
    assert!(
        bank_a.probe(&spaced) == ProbeKind::Unsupported,
        "the bank A built-in must not claim the letter-spaced GLS fixture"
    );
    assert!(
        bank_b.probe(&spaced) == ProbeKind::Unsupported,
        "the bank B built-in must not claim the letter-spaced GLS fixture"
    );
    for name in ["bank_a.pdf", "bank_b1.pdf", "bank_b2.pdf"].iter() {
        let path = find_testdata_dir().join(name);
        assert!(
            gls.probe(&path) == ProbeKind::Unsupported,
            "the letter-spacing-tolerant GLS probe must not claim the fixture {name}"
        );
    }
}

#[test]
fn mbox_file_is_accepted_by_the_mbox_builtin_only_and_yields_no_transactions() {
    // R002 through the HOST path: a .mbox file is claimed by exactly ONE
    // built-in, it yields ZERO transactions, and the single warning it reports
    // is the pinned R002 statement — the host can never append a transaction
    // from a mailbox.
    let mbox = scratch_file(
        "mbox_host",
        "thread.mbox",
        b"From anna@example.com Mon Apr 01 12:00:00 2024\nFrom: anna@example.com\nSubject: hi\n\nhello\n",
    );
    let host = Host {
        importers: builtin_importers(),
    };
    let outcome = import_file(&host, &mbox);

    let accepted: Vec<(String, String)> = outcome.accepted_by.clone();
    assert!(
        accepted == [(NAME_BUILT_IN_MBOX.to_string(), DIALECT_MBOX.to_string())],
        "accepted_by: {accepted:?}"
    );
    assert!(
        outcome.failed.is_empty(),
        "the mailbox entry must not fail here: {:?}",
        outcome.failed
    );
    assert!(
        outcome.transactions.is_empty(),
        "R002: a mailbox never yields transactions: {:?}",
        outcome.transactions
    );
    assert!(
        outcome.warnings == [MBOX_NO_TRANSACTIONS.to_string()],
        "the R002 warning: {:?}",
        outcome.warnings
    );

    // The extension probe is case-insensitive, and it is ONLY the mbox entry:
    // bank A and bank B decline a .mbox, the mbox entry claims a .MBOX, and it
    // declines a non-mbox name.
    let mbox_importer = BuiltInMbox;
    let bank_a = BuiltInBankA;
    let bank_b = BuiltInBankB;
    assert!(
        bank_a.probe(&mbox) == ProbeKind::Unsupported,
        "bank A must not claim a mailbox"
    );
    assert!(
        bank_b.probe(&mbox) == ProbeKind::Unsupported,
        "bank B must not claim a mailbox"
    );
    let upper = scratch_file("mbox_host", "THREAD.MBOX", b"From a@b\n\n\n");
    assert!(
        mbox_importer.probe(&upper) == ProbeKind::Dialect(DIALECT_MBOX.to_string()),
        "the extension probe is case-insensitive"
    );
    assert!(
        mbox_importer.probe(&std::path::Path::new("statement.pdf")) == ProbeKind::Unsupported,
        "the mbox entry claims no PDF"
    );

    remove_scratch("mbox_host");
}

#[test]
fn extensionless_mailbox_file_is_accepted_by_the_mbox_builtin_only() {
    // A Thunderbird profile stores each folder as an extension-less file
    // (INBOX, Gesendet, ...); the host must claim exactly such a file with
    // the mbox entry ALONE, and R002 must hold through it: zero transactions
    // and the one pinned warning.
    let mailbox = scratch_file(
        "mbox_host",
        "INBOX",
        b"From anna@example.com Mon Apr 01 12:00:00 2024\nFrom: anna@example.com\nSubject: hi\n\nhello\n",
    );
    let host = Host {
        importers: builtin_importers(),
    };
    let outcome = import_file(&host, &mailbox);

    let accepted: Vec<(String, String)> = outcome.accepted_by.clone();
    assert!(
        accepted == [(NAME_BUILT_IN_MBOX.to_string(), DIALECT_MBOX.to_string())],
        "accepted_by: {accepted:?}"
    );
    assert!(
        outcome.failed.is_empty(),
        "the mailbox entry must not fail here: {:?}",
        outcome.failed
    );
    assert!(
        outcome.transactions.is_empty(),
        "R002: an extension-less mailbox never yields transactions: {:?}",
        outcome.transactions
    );
    assert!(
        outcome.warnings == [MBOX_NO_TRANSACTIONS.to_string()],
        "the R002 warning: {:?}",
        outcome.warnings
    );

    remove_scratch("mbox_host");
}

#[test]
fn the_extensionless_probe_claims_only_the_separator_at_byte_zero() {
    // The content half of the probe, pinned in every direction: what claims,
    // what declines, and that a file WITH an extension is never read at all.
    let mailbox = BuiltInMbox;
    let dialect = ProbeKind::Dialect(DIALECT_MBOX.to_string());
    let receipt = b"From anna@example.com Mon Apr 01 12:00:00 2024\n\nhello\n";

    // Thunderbird-shaped names: spaces, a MIME-encoded umlaut.
    let folder = scratch_file("mbox_probe", "Alle Nachrichten", receipt);
    assert_eq!(mailbox.probe(&folder), dialect, "a spaced folder name");
    let encoded = scratch_file("mbox_probe", "Entw&APw-rfe", receipt);
    assert_eq!(mailbox.probe(&encoded), dialect, "a MIME-encoded name");

    // "From" WITHOUT the trailing space is not the separator.
    let fromage = scratch_file("mbox_probe", "Fromage", b"Fromage is a cheese\n");
    assert_eq!(mailbox.probe(&fromage), ProbeKind::Unsupported);

    // Other extension-less content declines: text, a lock-file number.
    let note = scratch_file("mbox_probe", "README", b"hello\n");
    assert_eq!(mailbox.probe(&note), ProbeKind::Unsupported);
    let lock = scratch_file("mbox_probe", "parent.lock", b"12345\n");
    assert_eq!(mailbox.probe(&lock), ProbeKind::Unsupported);

    // An empty file, and a path that does not exist: the probe cannot fail.
    let empty = scratch_file("mbox_probe", "empty", b"");
    assert_eq!(mailbox.probe(&empty), ProbeKind::Unsupported);
    let missing = scratch_root().join("mbox_probe").join("no-such-file");
    assert_eq!(mailbox.probe(&missing), ProbeKind::Unsupported);

    // An extension is NEVER content-probed: the profile's .msf index stays
    // declined even when its bytes would pass the separator check, and a
    // .mbox file is claimed by the extension ALONE.
    let index = scratch_file("mbox_probe", "INBOX.msf", receipt);
    assert_eq!(
        mailbox.probe(&index),
        ProbeKind::Unsupported,
        "an .msf index"
    );
    let plain = scratch_file("mbox_probe", "thread.mbox", b"no separator here\n");
    assert_eq!(mailbox.probe(&plain), dialect, "the extension alone claims");

    remove_scratch("mbox_probe");
}

#[test]
fn builtin_probing_is_by_content_not_by_name() {
    // Decision 13: the marker decides, so a bank A statement renamed to a bank B
    // file name is still the bank A built-in's file.
    let bank_a = BuiltInBankA;
    let bank_b = BuiltInBankB;
    let path = find_testdata_dir().join("bank_a.pdf");
    assert!(bank_a.probe(&path) == ProbeKind::Dialect(DIALECT_BANK_A.to_string()));
    assert!(bank_b.probe(&path) == ProbeKind::Unsupported);

    let path = find_testdata_dir().join("bank_b2.pdf");
    assert!(bank_b.probe(&path) == ProbeKind::Dialect(DIALECT_BANK_B.to_string()));
    assert!(bank_a.probe(&path) == ProbeKind::Unsupported);
}

#[test]
fn a_non_pdf_file_is_accepted_by_nobody() {
    // A text file is `Unsupported` for every built-in without reading it, so the
    // outcome is empty: no transactions, no warnings, and above all no error.
    let path = scratch_file(
        "non_pdf",
        "notes.txt",
        b"03.01.2024 REWE MARKT 12 -39,99 EUR\n",
    );
    let host = Host {
        importers: builtin_importers(),
    };
    let outcome = import_file(&host, &path);

    assert!(
        outcome.accepted_by.is_empty(),
        "a .txt file is nobody's: {:?}",
        outcome.accepted_by
    );
    assert!(outcome.transactions.is_empty());
    assert!(outcome.warnings.is_empty());
    assert!(
        outcome.failed.is_empty(),
        "no supporter means no failure: {:?}",
        outcome.failed
    );

    // The extension check is case-insensitive, so `.PDF` is the converter's
    // turn; these bytes are not a PDF, and that is a swallowed probe failure.
    let upper = scratch_file("non_pdf", "notes.PDF", b"Bank A AG -- not really a PDF\n");
    let outcome = import_file(&host, &upper);
    assert!(
        outcome.accepted_by.is_empty(),
        "junk bytes never support anything: {:?}",
        outcome.accepted_by
    );
    assert!(outcome.failed.is_empty());

    remove_scratch("non_pdf");
}

#[test]
fn probe_never_panics_on_a_junk_pdf() {
    // The review focus of the contract: probing junk must be a clean
    // `Unsupported`, even though it shells out to the converter.
    let bank_a = BuiltInBankA;
    let bank_b = BuiltInBankB;
    let path = scratch_file(
        "junk_pdf",
        "junk.pdf",
        b"this is not a PDF at all\x00\x01\x02",
    );
    assert!(bank_a.probe(&path) == ProbeKind::Unsupported);
    assert!(bank_b.probe(&path) == ProbeKind::Unsupported);

    // A file without any extension, and a file that does not exist at all, are
    // both answers of `Unsupported` rather than crashes.
    let missing = find_testdata_dir().join("absent-probe-target.pdf");
    assert!(bank_a.probe(&missing) == ProbeKind::Unsupported);
    let no_extension = scratch_file("junk_pdf", "noextension", b"whatever");
    assert!(bank_b.probe(&no_extension) == ProbeKind::Unsupported);

    remove_scratch("junk_pdf");
}

#[test]
fn two_supporters_extract_in_host_order() {
    // A file two importers claim gets extracted twice, in the order the host
    // lists them; merging duplicates is the store's problem (plan item 4.8 with
    // `technical::store_transactions`).
    let host = Host {
        importers: vec![
            Box::new(StubImporter {
                importer_name: "second-importer",
                dialect: "stub_b",
                text: STUB_STATEMENT,
            }),
            Box::new(StubImporter {
                importer_name: "first-importer",
                dialect: "stub_a",
                text: STUB_STATEMENT,
            }),
        ],
    };
    let path = std::path::Path::new("claimed-by-two.stub");
    let outcome = import_file(&host, &path);

    let accepted: Vec<String> = outcome
        .accepted_by
        .iter()
        .map(|(name, _)| name.clone())
        .collect();
    assert!(
        accepted == ["second-importer", "first-importer"],
        "probe order is host order: {accepted:?}"
    );
    assert!(
        outcome.transactions.len() == 2,
        "both extractions land: {:?}",
        outcome.transactions
    );
    let sources: Vec<String> = outcome
        .transactions
        .iter()
        .map(|row| row.source.clone())
        .collect();
    assert!(
        sources == ["claimed-by-two.stub", "claimed-by-two.stub"],
        "sources: {sources:?}"
    );
}

#[test]
fn annotations_from_two_supporters_are_concatenated_in_host_order() {
    // Decision D14: `FileOutcome::annotations` merges the annotations of every
    // supporter in HOST order, with no dedup and no sorting — dedup is the
    // store's last-wins job, and which of two rows survives is its decision, not
    // the host's. R002 holds through the same path: an annotation supporter
    // contributes no transaction.
    let host = Host {
        importers: vec![
            Box::new(AnnotatingImporter {
                importer_name: "second-supporter",
            }),
            Box::new(AnnotatingImporter {
                importer_name: "first-supporter",
            }),
        ],
    };
    let outcome = import_file(&host, std::path::Path::new("annotated-by-two.txt"));
    assert!(
        outcome.failed.is_empty(),
        "neither supporter failed: {:?}",
        outcome.failed
    );
    assert!(
        outcome.annotations.len() == 2,
        "both supporters' annotations land, not {}",
        outcome.annotations.len()
    );
    let texts: Vec<String> = outcome
        .annotations
        .iter()
        .map(|held| held.text.to_string())
        .collect();
    assert!(
        texts
            == [
                "annotation of second-supporter",
                "annotation of first-supporter"
            ],
        "the annotations follow the order of `accepted_by`: {texts:?}"
    );
    assert!(
        outcome.transactions.is_empty(),
        "an annotation-emitting supporter adds no transaction (R002): {:?}",
        outcome.transactions
    );
    for held in outcome.annotations.iter() {
        assert!(
            held.r#ref.is_empty() && held.confidence == CONF_PENDING,
            "a plugin-side annotation is PENDING: empty ref, {} — {held:?}",
            CONF_PENDING
        );
    }
}

#[test]
fn warnings_of_the_extractors_are_merged_as_text() {
    // The parser's typed line warnings become the human-readable text a `log`
    // event of plan item 4.8 carries, in host order.
    let host = Host {
        importers: vec![Box::new(StubImporter {
            importer_name: "unrecognized-importer",
            dialect: "stub",
            text: "Some document without a marker\n03.01.2024 REWE MARKT 12 -39,99 EUR\n",
        })],
    };
    let outcome = import_file(&host, std::path::Path::new("unrecognized.stub"));

    assert!(
        outcome.transactions.len() == 1,
        "the row is still parsed: {:?}",
        outcome.transactions
    );
    assert!(
        outcome.warnings.len() == 1,
        "the missing marker is reported: {:?}",
        outcome.warnings
    );
    assert!(
        outcome.warnings[0].starts_with("line 0: "),
        "warning text: {:?}",
        outcome.warnings[0]
    );
}

// ---------------------------------------------------------------------------
// Tests of plan item 4.4b: the plugin importer as an external process
// ---------------------------------------------------------------------------

/// The directory of the TEST-ONLY fixture scripts (`core/tests/fixtures`) —
/// `python3`, planning decision 12; the fake plugin is NOT a cargo target and
/// is never relied on through its executable bit, the core always runs
/// `python3 <script> …`.
#[cfg(test)]
fn find_fixture_dir() -> std::path::PathBuf {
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
                    "importer_host tests cannot find tests/fixtures relative to the test's working directory"
                );
            }
            Some(parent) => {
                dir = parent.to_path_buf();
            }
        }
    }
}

/// The argv of an [`ExecImporter`] running the fake plugin in one behavior
/// mode: `python3 core/tests/fixtures/fake_importer.py <mode> [extra…]`.
#[cfg(test)]
fn fake_plugin_argv(mode: &str, extra: &Vec<String>) -> Vec<String> {
    let mut argv: Vec<String> = Vec::new();
    argv.push("python3".to_string());
    argv.push(
        find_fixture_dir()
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

#[test]
fn fake_plugin_probe_false_never_extracts() {
    // The brief's acceptance mechanism, a FILESYSTEM MARKER: the fake plugin
    // writes the marker file ONLY if it ever receives an `extract` request,
    // and this test asserts that file was NEVER created. The marker sits in
    // this test's own sub-directory of the module-private scratch parent.
    let dir = scratch_root().join("fake_plugin");
    create_scratch_dir(&dir);
    let marker = dir.join("extract_marker.txt");
    // No leftovers from a failed earlier run.
    match std::fs::remove_file(&marker) {
        Err(_) => {}
        Ok(_) => {}
    }

    let host = Host {
        importers: vec![
            Box::new(ExecImporter::new(
                fake_plugin_argv("probe-false", &vec![marker.to_string_lossy().to_string()]),
                "fake-probe-false-plugin".to_string(),
                30,
            )),
            Box::new(StubImporter {
                importer_name: "stub-importer",
                dialect: "stub",
                text: STUB_STATEMENT,
            }),
        ],
    };
    let path = std::path::Path::new("nothing-is-read-by-the-fake-plugin.stub");
    let outcome = import_file(&host, &path);

    // The plugin WAS probed (its line was requested), answered `false`, and
    // the host — its contract, `import_file`'s own order — never asked it on.
    let accepted: Vec<String> = outcome
        .accepted_by
        .iter()
        .map(|(name, _)| name.clone())
        .collect();
    assert!(
        accepted == ["stub-importer".to_string()],
        "the probe-false plugin is no supporter: {accepted:?}"
    );
    assert!(
        outcome.transactions.len() == 1,
        "the stub's row survives: {:?}",
        outcome.transactions
    );
    assert!(
        outcome.failed.is_empty(),
        "a plugin simply declining is not a failure: {:?}",
        outcome.failed
    );

    // THE marker assertion (the mechanism the brief names): the file appears
    // only if the plugin ever saw an `extract` request.
    match std::fs::exists(&marker) {
        Ok(true) => {
            assert!(
                false,
                "the probe-false plugin received an extract request (the marker was written)"
            );
        }
        _ => {}
    }
    remove_scratch("fake_plugin");
}

#[test]
fn fake_plugin_nonzero_exit_names_plugin_others_run() {
    // `plugin-protocol.md` ("Process lifecycle"): a plugin that crashes
    // mid-run is reported NAMING the plugin, and the run continues — the
    // other importer (here the in-memory stub) still delivers its rows. The
    // fake plugin answers a
    // supported probe and then exits 1; the core's extract turn then meets a
    // dead child (closed input or closed output — either route FAILS, naming
    // the plugin and carrying its stderr/exit status).
    let host = Host {
        importers: vec![
            Box::new(ExecImporter::new(
                fake_plugin_argv("exit-after-probe", &Vec::new()),
                "fake-exiting-plugin".to_string(),
                30,
            )),
            Box::new(StubImporter {
                importer_name: "stub-importer",
                dialect: "stub",
                text: STUB_STATEMENT,
            }),
        ],
    };
    let path = std::path::Path::new("nothing-is-read-by-the-fake-plugin.stub");
    let outcome = import_file(&host, &path);

    assert!(
        outcome.accepted_by.len() == 2,
        "the probe said true, so it WAS a supporter: {:?}",
        outcome.accepted_by
    );
    assert!(
        outcome.failed.len() == 1,
        "exactly one failure: {:?}",
        outcome.failed
    );
    assert!(
        outcome.failed[0].0 == *"fake-exiting-plugin",
        "the failure names the plugin: {:?}",
        outcome.failed[0]
    );
    match &outcome.failed[0].1 {
        ImportError::Failed(text) => {
            assert!(
                text.contains("fake-exiting-plugin"),
                "the failure text names the plugin: {text}"
            );
        }
        other => {
            assert!(false, "the plugin exit must be a Failed, got {other:?}");
        }
    }
    assert!(
        outcome.transactions.len() == 1,
        "the healthy stub's row survives: {:?}",
        outcome.transactions
    );
    assert!(outcome.transactions[0].money.amount == -3999);

    // A plugin that cannot even be SPAWNED is simply `Unsupported` — the
    // `Importer` contract forbids a failing probe — never a panic.
    let missing_host = Host {
        importers: vec![Box::new(ExecImporter::new(
            vec!["definitely-not-a-plugin-xyz".to_string()],
            "missing-plugin".to_string(),
            5,
        ))],
    };
    let outcome = import_file(&missing_host, path);
    assert!(
        outcome.accepted_by.is_empty(),
        "an unspawnable plugin declines: {:?}",
        outcome.accepted_by
    );
    assert!(
        outcome.failed.is_empty(),
        "declining is not failing: {:?}",
        outcome.failed
    );
}

#[test]
fn fake_plugin_timeout_killed() {
    // The review focus: NO infinite waits. The fake plugin answers the probe
    // and then SLEEPS 30 s without answering the extract request; the host
    // bounds every read by `timeout_secs` (1 here), kills and reaps the
    // child, and refuses with a `timed out` text — the wall clock proving the
    // bound, not the fixture's sleep.
    let importer = ExecImporter::new(
        fake_plugin_argv("sleep-after-probe", &Vec::new()),
        "fake-sleeping-plugin".to_string(),
        1,
    );
    let path = std::path::Path::new("nothing-is-read-by-the-fake-plugin.stub");
    let started = std::time::Instant::now();
    let probe = importer.probe(path);
    assert!(
        probe == ProbeKind::Dialect("sleepy".to_string()),
        "the fake plugin supports and names its dialect: {probe:?}"
    );
    let got = importer.extract_transactions(path);
    let elapsed = started.elapsed();

    match got {
        Err(ImportError::Failed(text)) => {
            assert!(
                text.contains("timed out"),
                "the refusal says timed out: {text}"
            );
            assert!(
                text.contains("fake-sleeping-plugin"),
                "the refusal names the plugin: {text}"
            );
            assert!(text.contains("1 s"), "the refusal names the window: {text}");
        }
        other => {
            assert!(
                false,
                "a plugin that never answers must fail, got {other:?}"
            );
        }
    }
    assert!(
        elapsed.as_secs() < 5,
        "the 1 s window bounded the run, but it took {seconds} s",
        seconds = elapsed.as_secs_f64().to_string()
    );

    // Decision 15: the killed child is GONE; a second extract on the same
    // instance is refused WITHOUT spawning a second child for the file-run.
    match importer.extract_transactions(path) {
        Err(ImportError::Failed(text)) => {
            assert!(
                text.contains("fake-sleeping-plugin"),
                "the refusal names the importer: {text}"
            );
        }
        other => {
            assert!(
                false,
                "no second child for the same file-run, got {other:?}"
            );
        }
    }
}

#[test]
fn reaping_a_child_whose_stdout_a_grandchild_holds_stays_bounded() {
    // The one plugin scenario that made the old `PluginChild::reap` unbounded:
    // a plugin that exits AFTER handing its stdout to a grandchild leaves the
    // pipe's write side open, so the reader thread never sees EOF and joining
    // it waits forever — hanging the whole import, and the run behind it. The
    // reap now bounds that wait through the reader's completion channel
    // ([`REAPER_GRACE_SECS`]) and detaches the thread instead; the failure
    // still lands, still names the plugin, and the wall clock keeps the bound
    // pinned. The grandchild sleeps 5 s, comfortably past the grace window.
    let importer = ExecImporter::new(
        fake_plugin_argv("grandchild-holds-stdout", &Vec::new()),
        "leaky-stdout-plugin".to_string(),
        1,
    );
    let path = std::path::Path::new("statement.pdf");
    let probe = importer.probe(path);
    assert!(
        probe == ProbeKind::Dialect("leaky".to_string()),
        "the plugin supports the file before it disappears: {probe:?}"
    );

    let started = std::time::Instant::now();
    let got = importer.extract_transactions(path);
    let elapsed = started.elapsed();

    match got {
        Err(ImportError::Failed(text)) => {
            assert!(
                text.contains("leaky-stdout-plugin"),
                "the failure still names the plugin: {text}"
            );
        }
        other => {
            assert!(
                false,
                "a child a grandchild outlives must fail, not hand back {other:?}"
            );
        }
    }
    assert!(
        elapsed.as_secs() < 5,
        "the reap of the stuck reader took {seconds} s, so the wait stayed bounded",
        seconds = elapsed.as_secs_f64().to_string()
    );
}

#[test]
fn chatty_stderr_does_not_time_out() {
    // Issue #3 acceptance, part one: a plugin that writes ~200 KB of stderr
    // (more than an OS pipe buffer) WHILE ANSWering the extract request must be
    // believed, not misreported. Before the fix the child blocked on its full
    // stderr pipe mid-write, nothing more arrived on stdout, and the host
    // called the run a `timed out`. Now the host pumps stderr from the spawn
    // on, the child never blocks, and the transactions land.
    let importer = ExecImporter::new(
        fake_plugin_argv("chatty-stderr", &Vec::new()),
        "chatty-stderr-plugin".to_string(),
        30,
    );
    let path = std::path::Path::new("statement.pdf");
    let probe = importer.probe(path);
    assert!(
        probe == ProbeKind::Dialect("chatty".to_string()),
        "the chatty plugin supports the file: {probe:?}"
    );

    let started = std::time::Instant::now();
    let got = importer.extract_transactions(path);
    let elapsed = started.elapsed();

    match got {
        Ok(got) => {
            assert!(
                got.transactions.len() == 1,
                "the answer lands across 200 KB of stderr: {:?}",
                got.transactions
            );
            assert!(
                got.transactions[0].money.amount == -3999,
                "the row decodes intact: {:?}",
                got.transactions[0]
            );
        }
        Err(reason) => {
            assert!(
                false,
                "a chatty plugin must not be reported failed, least of all as a timeout: {reason:?}"
            );
        }
    }
    // The wall clock pins it: Ok already excludes the timeout route, but a run
    // that had to WAIT out the window would be reported here instead. The
    // margin is deliberately generous (the Phase-3d lesson: never tighter
    // than the honest bound plus slack).
    assert!(
        elapsed.as_secs() < 20,
        "the answer arrived long before the 30 s window, extract took {seconds} s",
        seconds = elapsed.as_secs_f64().to_string()
    );
}

#[test]
fn dropped_stderr_is_named() {
    // Issue #3 acceptance, part two: the bounded pump gives a plugin roomless
    // to ramble, but it does NOT pretend nothing was lost — the stderr buffer
    // keeps only the newest `STDERR_CAP_BYTES` and names the loss
    // ("bytes of stderr dropped"), and that marker rides the typed failure
    // together with the CONFIGURED plugin name. The fake floods 400 KB of
    // stderr after its supported probe and exits 1.
    let importer = ExecImporter::new(
        fake_plugin_argv("huge-stderr", &Vec::new()),
        "huge-stderr-plugin".to_string(),
        30,
    );
    let path = std::path::Path::new("statement.pdf");
    let probe = importer.probe(path);
    assert!(
        probe == ProbeKind::Dialect("huge".to_string()),
        "the plugin supports before its stderr flood: {probe:?}"
    );

    match importer.extract_transactions(path) {
        Err(ImportError::Failed(text)) => {
            assert!(
                text.contains("bytes of stderr dropped"),
                "the bounded buffer says which bytes it lost: {text}"
            );
            assert!(
                text.contains("huge-stderr-plugin"),
                "the failure names the plugin: {text}"
            );
        }
        other => {
            assert!(
                false,
                "a plugin that floods stderr and exits 1 must fail, got {other:?}"
            );
        }
    }
}

#[test]
fn total_budget_ends_a_slow_chatter() {
    // Issue #4 acceptance: the window is ONE TOTAL budget over the whole
    // conversation, not a window restarted per read. The fake plugin answers
    // the probe, then dribbles one VALID `transactions` line every 0.9 s and
    // only sends the `end` terminator after 10 s. With a 2 s total budget the
    // run must end at that budget with the pinned timeout text — naming the
    // CONFIGURED window, not the leftover of it.
    let importer = ExecImporter::new(
        fake_plugin_argv("slow-lines", &Vec::new()),
        "slow-chatter-plugin".to_string(),
        2,
    );
    let path = std::path::Path::new("statement.pdf");
    let probe = importer.probe(path);
    assert!(
        probe == ProbeKind::Dialect("slow".to_string()),
        "the slow plugin supports the file: {probe:?}"
    );

    let started = std::time::Instant::now();
    let got = importer.extract_transactions(path);
    let elapsed = started.elapsed();

    match got {
        Err(ImportError::Failed(text)) => {
            assert!(
                text.contains("timed out after 2 s"),
                "the timeout text names the 2 s CONFIGURED window: {text}"
            );
            assert!(
                text.contains("slow-chatter-plugin"),
                "the failure names the plugin: {text}"
            );
        }
        other => {
            assert!(
                false,
                "a plugin that dribbles lines forever must be cut off by the total budget, got {other:?}"
            );
        }
    }
    // Generous margin only (the Phase-3d lesson): the budget, not the fixture's
    // 10 s, bounded the run. Nothing tighter than that.
    assert!(
        elapsed.as_secs() < 6,
        "the total budget ended the run, extract took {seconds} s",
        seconds = elapsed.as_secs_f64().to_string()
    );
}

#[test]
fn fake_plugin_transactions_decoded() {
    // The wire object of `plugin-protocol.md` ("Transactions on the wire"):
    // `amount` an INTEGER of MINOR UNITS (hence the store-side constructor
    // `from_stored`, never `from_parts`, which would re-scale), `date` the
    // canonical `YYYY-MM-DD` text, the text fields carried through.
    // Decision 16: the CORE computes the id and DISCARDS any wire id — the
    // fixture sends a bogus `"id":"deadbeef"` on the first line.
    let importer = ExecImporter::new(
        fake_plugin_argv("transactions", &Vec::new()),
        "fake-transaction-plugin".to_string(),
        30,
    );
    let path = std::path::Path::new("statement.pdf");
    assert!(importer.probe(path) == ProbeKind::Dialect("bank_x".to_string()));
    let got = match importer.extract_transactions(path) {
        Err(reason) => {
            assert!(false, "the fake plugin's rows must decode, got {reason:?}");
            return;
        }
        Ok(got) => got,
    };
    assert!(
        got.warnings.is_empty(),
        "the fake plugin says nothing else: {:?}",
        got.warnings
    );
    assert!(
        got.transactions.len() == 2,
        "two rows and the terminator: {:?}",
        got.transactions
    );

    let first = &got.transactions[0];
    assert!(
        first.date == "2024-01-03".to_string(),
        "the wire's canonical date carries through: {first:?}"
    );
    assert!(
        first.money.amount == -3999,
        "the wire's integer is already minor units, no re-scaling: {first:?}"
    );
    assert!(
        first.money.currency == "EUR".to_string(),
        "currency: {first:?}"
    );
    assert!(
        first.description == "REWE MARKT 12".to_string(),
        "description: {first:?}"
    );
    assert!(
        first.counterparty == "REWE MARKET".to_string(),
        "counterparty: {first:?}"
    );
    assert!(
        first.source == "statement.pdf".to_string(),
        "source: {first:?}"
    );

    // Decision 16, pinned: the id equals the CORE-computed base id even
    // though the plugin sent `"id":"deadbeef"`.
    let expected = crate::technical::id::base_id(
        "2024-01-03",
        -3999,
        "EUR",
        "REWE MARKT 12",
        "REWE MARKET",
        "statement.pdf",
    );
    assert!(
        first.id == expected,
        "the core-computed id wins over the wire id: [{}] != [{expected}]",
        first.id
    );

    let second = &got.transactions[1];
    assert!(
        second.date == "2024-01-09".to_string() && second.money.amount == -5990,
        "the second row decodes exactly: {second:?}"
    );
    let expected_second = crate::technical::id::base_id(
        "2024-01-09",
        -5990,
        "EUR",
        "DINNER ZUR LEITZ",
        "ZUR LEITZ",
        "statement.pdf",
    );
    assert!(
        second.id == expected_second,
        "the id is computed even for a line without any id: [{}] != [{expected_second}]",
        second.id
    );
}

#[test]
fn a_missing_converter_is_the_typed_converter_missing_variant() {
    // Amendment A4, tested per the T5 notes' ruling: NO public API was widened
    // and no trait method added — the mapping is pinned INSIDE the module with
    // a REAL `PdfTextError::ToolMissing`, obtained through the already-public
    // `pdf_text::extract_text_with` seam (decision 6) by an unfindable program
    // name, and run through the existing `import_error_of` that the built-in
    // extract path already uses. No PATH hacks.
    let path = find_testdata_dir().join("bank_a.pdf");
    match crate::technical::pdf_text::extract_text_with("definitely-not-pdftotext-xyz", &path) {
        Err(reason) => {
            assert!(
                reason == PdfTextError::ToolMissing,
                "the injected program cannot exist, so the tool is missing: {reason:?}"
            );
            assert!(
                import_error_of(reason) == ImportError::ConverterMissing,
                "the host maps the missing converter to the typed ConverterMissing variant, never to a Failed string"
            );
        }
        Ok(text) => {
            assert!(
                false,
                "the injected program cannot exist, yet the extract handed back {chars} characters",
                chars = text.len().to_string()
            );
        }
    }
}

/// Create — cleaning first, so a failed earlier run cannot leave a stale
/// `plugins` key behind — the scratch DATA DIRECTORY of an `exec_importers`
/// test and return its ABSOLUTE path: the join `exec_importers` performs for a
/// relative `plugins` entry only means what it says when the anchor is
/// absolute. Never the shared `test-scratch` directory; the module-private
/// `SCRATCH_PARENT` of this module is used instead.
#[cfg(test)]
fn scratch_data_dir(sub: &str) -> std::path::PathBuf {
    let dir = scratch_root().join(sub);
    match std::fs::remove_dir_all(&dir) {
        Err(_) => {}
        Ok(_) => {}
    }
    create_scratch_dir(&dir);
    let cwd = match std::env::current_dir() {
        Err(reason) => {
            panic!("the exec_importers test cannot find its working directory: {reason}");
        }
        Ok(cwd) => cwd,
    };
    return cwd.join(&dir);
}

/// Write one `plugins` key into the scratch data directory's `phin.toml`.
#[cfg(test)]
fn write_plugins_key(dir: &Path, text: &str) {
    match std::fs::write(
        &dir.join(crate::technical::transport_cfg::CONFIG_FILE_NAME.to_string()),
        text.to_string(),
    ) {
        Err(reason) => {
            panic!("cannot write the exec_importers scratch phin.toml: {reason}");
        }
        Ok(_) => {}
    }
}

/// Create one EXISTING file below the scratch data directory, parent directories
/// included, and return its path — deliberately WITHOUT the executable bit, so
/// that "the configured plugin exists" and "the configured plugin can be
/// started" stay separate questions for these tests.
#[cfg(test)]
fn scratch_plugin_file(dir: &Path, relative: &str) -> std::path::PathBuf {
    let path = dir.join(relative);
    match path.parent() {
        None => {}
        Some(parent) => match std::fs::create_dir_all(parent) {
            Err(reason) => {
                panic!(
                    "cannot create the scratch plugin directory [{}]: {reason}",
                    parent.display()
                );
            }
            Ok(_) => {}
        },
    }
    match std::fs::write(&path, "#!/bin/sh\nexit 0\n".to_string()) {
        Err(reason) => {
            panic!(
                "cannot write the scratch plugin [{}]: {reason}",
                path.display()
            );
        }
        Ok(_) => {}
    }
    return path;
}

/// Give one scratch plugin file the EXECUTABLE bit (`0o755`, planning
/// decision 29). [`scratch_plugin_file`] deliberately leaves the bit CLEAR,
/// so the tests that need an entry `exec_importers` actually BUILDS set the
/// bit themselves — and only the UNIX build has a bit to set: on other
/// targets the discovery check is existence-only, so a plain file passes
/// there regardless (planning decision 29 again, the documented path).
#[cfg(test)]
#[cfg(unix)]
fn scratch_executable(path: &Path) {
    use std::os::unix::fs::PermissionsExt;
    match std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)) {
        Err(reason) => {
            panic!(
                "cannot set the executable bit on the scratch plugin [{}]: {reason}",
                path.display()
            );
        }
        Ok(_) => {}
    }
}

/// The scratch plugin script of one malformed-shape case: it speaks the framing
/// of `plugin-protocol.md` (supported `probe`, then the extract answer) and
/// prints the ONE annotation line it is handed as argv[1] — the line the
/// CALLING test passes to the child — so this module's tests can hand the host
/// an annotation object of THEIR choosing without a new mode entering the shared
/// `fixtures/fake_importer.py` fixture; that fixture's `annotation` mode stays
/// the pin of the ACCEPTED shape.
#[cfg(test)]
fn scratch_plugin_script(sub: &str) -> std::path::PathBuf {
    let script = r###"import json, sys

line = sys.argv[1]
for request in sys.stdin:
    request = json.loads(request)
    if request.get("cmd") == "probe":
        print(json.dumps({"v": 1, "event": "probe", "supported": True,
                          "kind": "annotating", "name": "shape-plugin"}), flush=True)
    elif request.get("cmd") == "extract":
        print(line, flush=True)
        print(json.dumps({"v": 1, "event": "end"}), flush=True)
"###;
    let path = scratch_file(sub, "malformed_annotation.py", script.as_bytes());
    // The script must SURVIVE being written: a silently truncated file answers
    // nothing at all, and the test would then report a child failure instead of
    // the malformed line it means to pin.
    match std::fs::read_to_string(&path) {
        Err(reason) => {
            panic!(
                "cannot read the scratch plugin script back [{:?}]: {reason}",
                path
            );
        }
        Ok(text) => {
            if !text.contains("sys.argv[1]") {
                panic!("the scratch plugin script of [{sub}] was not written whole: [{text}]");
            }
        }
    }
    return path;
}

#[test]
fn exec_importers_resolves_relative_paths_against_the_data_dir() {
    // Plan item 4.4b, user decision G3 and task T5: the NAME is the configured
    // path string VERBATIM; a RELATIVE entry resolves against the data
    // directory and an absolute one is kept (`data-files.md`) — asserted here
    // through the argv the child would ACTUALLY be started with, not only
    // through the name that rides the error events.
    let dir = scratch_data_dir("exec_importers");
    let relative = "./importers/bank-x";
    // An absolute entry inside the SAME scratch tree: kept verbatim.
    let absolute_entry = dir.join("importers/bank-y").to_string_lossy().to_string();
    let relative_path = scratch_plugin_file(&dir, relative);
    let absolute_path = scratch_plugin_file(&dir, "importers/bank-y");
    // Both entries must PASS the issue-#2 discovery check (executable bit,
    // planning decision 29) to become importers at all.
    #[cfg(unix)]
    scratch_executable(&relative_path);
    #[cfg(unix)]
    scratch_executable(&absolute_path);
    write_plugins_key(
        &dir,
        &format!("plugins = [\"{relative}\", \"{absolute_entry}\"]\n"),
    );

    let (importers, issues) = exec_importers(&dir);
    assert!(
        issues.is_empty(),
        "a well-shaped plugins key of existing executables is clean: {issues:?}"
    );
    assert!(
        importers.len() == 2,
        "one importer per configured path: {:?}",
        importers.len()
    );
    assert!(
        importers[0].name() == relative.to_string(),
        "the name is the configured path string: {:?}",
        importers[0].name()
    );
    assert!(
        importers[1].name() == absolute_entry.clone(),
        "absolute paths keep their name: {:?}",
        importers[1].name()
    );

    // THE wiring, through the helper `exec_importers` boxes: `argv[0]` is the
    // RESOLVED executable path, not the configured text.
    let wired = exec_importer_for(relative, &dir);
    assert!(
        wired.argv.len() == 1,
        "a `plugins` entry is one executable, no arguments: {:?}",
        wired.argv
    );
    assert!(
        Path::new(&wired.argv[0]) == dir.join(relative).as_path(),
        "a RELATIVE entry resolves against the data directory {dir:?}, got [{}]",
        wired.argv[0]
    );
    assert!(
        wired.name == relative.to_string(),
        "the name is the configured text, not the resolved path: {:?}",
        wired.name
    );
    let wired_absolute = exec_importer_for(&absolute_entry, &dir);
    assert!(
        wired_absolute.argv.len() == 1,
        "a `plugins` entry is one executable, no arguments: {:?}",
        wired_absolute.argv
    );
    assert!(
        Path::new(&wired_absolute.argv[0]) == Path::new(&absolute_entry),
        "an ABSOLUTE entry is kept as given, got [{}]",
        wired_absolute.argv[0]
    );

    // Executable, but answering NOTHING: this fixture exits 0 without a
    // probe answer, so it still supports nothing — the `Importer` contract
    // forbids a failing probe, so a plugin that declines by silence DECLINES
    // — it never reaches the run as a failure and never panics.
    let host = Host { importers };
    let outcome = import_file(&host, std::path::Path::new("nothing-is-not-spawned.stub"));
    assert!(
        outcome.accepted_by.is_empty(),
        "a plugin that answers nothing supports nothing: {:?}",
        outcome.accepted_by
    );
    assert!(
        outcome.failed.is_empty(),
        "a declining plugin is not a failing one: {:?}",
        outcome.failed
    );
    remove_scratch("exec_importers");
}

#[test]
fn exec_importers_reports_a_configured_plugin_that_does_not_exist() {
    // A `plugins` entry whose executable is NOT there must not silently build an
    // `ExecImporter` that declines every probe — that is how a typo in the
    // configuration stayed invisible forever. Discovery reports it TYPED, with
    // the CONFIGURED path, while the entries that DO exist keep their importer:
    // one broken path may not cost the run the other plugins.
    let dir = scratch_data_dir("exec_importers_missing_plugin");
    let present_path = scratch_plugin_file(&dir, "./present");
    // The healthy entry must PASS the issue-#2 discovery check (executable
    // bit) to be the importer this test keeps.
    #[cfg(unix)]
    scratch_executable(&present_path);
    write_plugins_key(
        &dir,
        "plugins = [\"./present\", \"./absent\", \"/opt/phin/importers/nowhere\"]\n",
    );
    let (importers, issues) = exec_importers(&dir);

    assert!(
        importers.len() == 1,
        "only the existing executables become importers: got {}",
        importers.len().to_string()
    );
    assert!(
        importers[0].name() == "./present".to_string(),
        "the healthy entry survives: {:?}",
        importers[0].name()
    );
    assert!(
        issues.len() == 2,
        "one typed complaint per missing executable: {issues:?}"
    );
    let named: Vec<String> = issues
        .iter()
        .map(|issue| match issue {
            ConfigIssue::PluginNotFound(configured) => configured.clone(),
            other => {
                format!("unexpected {other:?}")
            }
        })
        .collect();
    assert!(
        named
            == [
                "./absent".to_string(),
                "/opt/phin/importers/nowhere".to_string()
            ],
        "the complaint names the CONFIGURED path verbatim and is of the documented variant: {named:?}"
    );

    // The `Importer` probe contract stays intact: what IS handed out only ever
    // declines (this scratch plugin exits 0 without an answer), it never
    // fails a run.
    let host = Host { importers };
    let outcome = import_file(&host, std::path::Path::new("nothing-is-not-spawned.stub"));
    assert!(
        outcome.accepted_by.is_empty() && outcome.failed.is_empty(),
        "a probe cannot fail, and a plugin answering nothing declines quietly: {outcome:?}"
    );
    remove_scratch("exec_importers_missing_plugin");
}

#[cfg(unix)]
#[test]
fn configured_plugin_without_exec_bit_is_named() {
    // UPSTREAM ISSUE #2, the whole point of the fix: `exec_importers` used to
    // check EXISTENCE ONLY, so a `plugins` entry whose executable bit is
    // clear stayed INVISIBLE — the `Importer` probe contract forbids a
    // failing probe, so it would decline every file forever. The entry is
    // now reported TYPED, naming the CONFIGURED path verbatim, and NO
    // importer is built for it.
    let dir = scratch_data_dir("configured_plugin_without_exec_bit_is_named");
    let path = scratch_plugin_file(&dir, "./imp");
    // The pinned 0o644: readable, NOT executable.
    use std::os::unix::fs::PermissionsExt;
    match std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o644)) {
        Err(reason) => {
            panic!(
                "cannot pin the scratch plugin at 0o644 [{}]: {reason}",
                path.display()
            );
        }
        Ok(_) => {}
    }
    write_plugins_key(&dir, "plugins = [\"./imp\"]\n");
    let (importers, issues) = exec_importers(&dir);
    assert!(
        importers.is_empty(),
        "a non-executable entry hands out NO importer: {:?}",
        importers.len()
    );
    assert!(
        issues == [ConfigIssue::PluginNotExecutable("./imp".to_string())],
        "the complaint is the typed PluginNotExecutable naming the CONFIGURED path: {issues:?}"
    );
    remove_scratch("configured_plugin_without_exec_bit_is_named");
}

#[test]
fn missing_configured_plugin_still_plugin_not_found() {
    // The PINNED rule the issue-#2 fix must NOT change: a configured entry
    // that is NOT THERE keeps the `PluginNotFound` complaint it always had
    // (the fuller mix is `exec_importers_reports_a_configured_plugin_that_
    // does_not_exist`, which stayed green).
    let dir = scratch_data_dir("missing_configured_plugin_still_plugin_not_found");
    write_plugins_key(&dir, "plugins = [\"./absent\"]\n");
    let (importers, issues) = exec_importers(&dir);
    assert!(
        importers.is_empty(),
        "a nowhere entry hands out no importer: {:?}",
        importers.len()
    );
    assert!(
        issues == [ConfigIssue::PluginNotFound("./absent".to_string())],
        "the missing entry keeps its documented variant: {issues:?}"
    );
    remove_scratch("missing_configured_plugin_still_plugin_not_found");
}

#[cfg(unix)]
#[test]
fn executable_plugin_passes_the_check() {
    // The OTHER half of planning decision 29: a file with mode 0o755 PASSES
    // the check — no complaint, and the importer IS built.
    let dir = scratch_data_dir("executable_plugin_passes_the_check");
    let path = scratch_plugin_file(&dir, "./imp");
    scratch_executable(&path);
    write_plugins_key(&dir, "plugins = [\"./imp\"]\n");
    let (importers, issues) = exec_importers(&dir);
    assert!(issues.is_empty(), "a 0o755 entry is clean: {issues:?}");
    assert!(
        importers.len() == 1,
        "one configured plugin: {:?}",
        importers.len()
    );
    remove_scratch("executable_plugin_passes_the_check");
}

#[test]
fn fake_plugin_probe_that_omits_kind_extracts_with_the_resolved_dialect() {
    // The probe answer's `kind` is OPTIONAL on the wire; when it is omitted the
    // host falls back to the configured identity — and the CHILD must be told
    // that SAME resolved value instead of an empty string (the review finding:
    // a host logging one dialect while sending `"kind":""`). The fake plugin
    // echoes the request's `kind` into a transaction's `description`, so what
    // this asserts is the byte the plugin actually received.
    let importer = ExecImporter::new(
        fake_plugin_argv("probe-no-kind", &Vec::new()),
        "fake-name-only-plugin".to_string(),
        30,
    );
    let path = std::path::Path::new("statement.pdf");
    let probe = importer.probe(path);
    assert!(
        probe == ProbeKind::Dialect("fake-name-only-plugin".to_string()),
        "a kind-less supported probe falls back to the configured identity: {probe:?}"
    );
    let got = match importer.extract_transactions(path) {
        Err(reason) => {
            assert!(false, "the echo line must decode, got {reason:?}");
            return;
        }
        Ok(got) => got,
    };
    assert!(
        got.transactions.len() == 1,
        "one echoed row and the terminator: {:?}",
        got.transactions
    );
    assert!(
        got.transactions[0].description == "kind=[fake-name-only-plugin]".to_string(),
        "the extract request carried the RESOLVED dialect, neither an empty kind nor no kind at all: got [{desc}]",
        desc = got.transactions[0].description
    );
}

#[test]
fn fake_plugin_annotation_event_lands_as_a_pending_annotation() {
    // Decision D8, replacing the Phase-4 refusal this task deletes: the fake
    // plugin answers a supported probe and then sends the `annotation` event of
    // `plugin-protocol.md` ("Mail importers use the same `extract` shape but
    // emit annotation objects") followed by the `end` terminator. The host
    // decodes that into ONE PENDING annotation — EMPTY `ref`, confidence forced
    // to the pending 0.4 whatever the plugin's own 0.9 said, `source` the file
    // NAME, id the mail formula — and NO transaction (R002).
    let importer = ExecImporter::new(
        fake_plugin_argv("annotation", &Vec::new()),
        "fake-annotation-plugin".to_string(),
        30,
    );
    let path = std::path::Path::new("mail_paypal.mbox");
    let probe = importer.probe(path);
    assert!(
        probe == ProbeKind::Dialect("annotating".to_string()),
        "the fake plugin supports the mailbox: {probe:?}"
    );
    let got = match importer.extract_transactions(path) {
        Err(reason) => {
            assert!(
                false,
                "a well-formed annotation event is no failure, got {reason:?}"
            );
            return;
        }
        Ok(got) => got,
    };
    assert!(
        got.transactions.is_empty(),
        "an annotation-emitting plugin adds NO transaction (R002), got {:?}",
        got.transactions
    );
    assert!(
        got.annotations.len() == 1,
        "the one annotation event lands as exactly one record: {:?}",
        got.annotations
    );
    let built = match got.annotations.first() {
        None => {
            return;
        }
        Some(held) => held,
    };
    // What the fake plugin sent, verbatim out of `fixtures/fake_importer.py`
    // (`annotation` mode), so the decoded fields are checked against THEIR
    // SOURCE and nothing else.
    let text = "PayPal payment to a fake counterparty".to_string();
    let items: Vec<String> = vec!["1x book, 1x ebook".to_string()];
    let source = "mail_paypal.mbox";
    assert!(
        built.text == text,
        "the `text` is decoded verbatim: {built:?}"
    );
    assert!(
        built.items == items,
        "the `items` array is decoded verbatim: {built:?}"
    );
    assert!(
        built.source == source.to_string(),
        "`source` is the file NAME of what the plugin sent: {built:?}"
    );
    assert!(
        built.r#ref.is_empty(),
        "a plugin annotation carries NO ref of its own: {built:?}"
    );
    assert!(
        built.confidence == CONF_PENDING,
        "the confidence is FORCED to the pending {CONF_PENDING}, never the 0.9 the plugin sent: {}",
        built.confidence
    );
    assert!(
        built.id
            == crate::technical::mail_annotate::annotation_id(
                &source_basename(source),
                &text,
                &items
            ),
        "the id is the mail formula of the reduced source, recomputed by the core: {built:?}"
    );
}

#[test]
fn plugin_annotation_line_with_wrong_shape_fails_the_plugin() {
    // Task T4, edge case: a malformed annotation object is the typed failure
    // NAMING the plugin — the same failure style an invalid transaction line
    // gets — so a typo in the plugin's line becomes visible instead of silently
    // storing an empty annotation. Two shapes: NO `text` at all, and a
    // `confidence` that is the STRING "high" (a number is accepted and IGNORED,
    // a non-number is refused).
    //
    // The lines come from a scratch plugin script written by THIS test, so the
    // pinned `fixtures/fake_importer.py` stays the fixture of the accepted
    // shape and nothing else changes its modes.
    let cases: [(&str, &str); 2] = [
        (
            "no-text",
            "{\"v\":1,\"event\":\"annotation\",\"source\":\"mail_paypal.mbox\",\"items\":[]}",
        ),
        (
            "confidence-is-a-string",
            "{\"v\":1,\"event\":\"annotation\",\"text\":\"a receipt\",\"source\":\"mail_paypal.mbox\",\"confidence\":\"high\"}",
        ),
    ];
    for (case, line) in cases {
        let script = scratch_plugin_script(case);
        let importer = ExecImporter::new(
            vec![
                "python3".to_string(),
                script.to_string_lossy().to_string(),
                line.to_string(),
            ],
            "shape-plugin".to_string(),
            30,
        );
        let path = std::path::Path::new("mail_paypal.mbox");
        let probe = importer.probe(path);
        assert!(
            probe == ProbeKind::Dialect("annotating".to_string()),
            "[{case}]: the scratch plugin supports the file: {probe:?}"
        );
        match importer.extract_transactions(path) {
            Ok(got) => {
                remove_scratch(case);
                assert!(
                    false,
                    "[{case}]: a malformed annotation line is a failure, not {} transaction(s) and {} annotation(s)",
                    got.transactions.len(),
                    got.annotations.len()
                );
            }
            Err(reason) => match &reason {
                ImportError::Failed(text) => {
                    assert!(
                        text.contains("plugin ") && text.contains("invalid annotation line"),
                        "[{case}]: the typed failure names the plugin and the bad line, got [{text}]"
                    );
                }
                other => {
                    remove_scratch(case);
                    assert!(
                        false,
                        "[{case}]: a malformed annotation line is the typed `Failed` of the host, not {other:?}"
                    );
                }
            },
        }
        remove_scratch(case);
    }
}

#[test]
fn exec_importers_hands_out_the_default_timeout() {
    // Planning decision 11: the timeout `exec_importers` configures is the
    // documented default of `plugin-protocol.md` ("Process lifecycle"), 60
    // seconds — pinned ON THE WIRING of the plugin, not merely next to the
    // constant. The bound's
    // EFFECT is `fake_plugin_timeout_killed`, which carries 1 s.
    let dir = scratch_data_dir("exec_importers_timeout");
    let imp_path = scratch_plugin_file(&dir, "./imp");
    // The entry must PASS the issue-#2 discovery check to be handed out.
    #[cfg(unix)]
    scratch_executable(&imp_path);
    write_plugins_key(&dir, "plugins = [\"./imp\"]\n");
    let (importers, issues) = exec_importers(&dir);
    assert!(issues.is_empty(), "clean key: {issues:?}");
    assert!(
        importers.len() == 1,
        "one configured plugin: {:?}",
        importers.len()
    );
    assert!(
        importers[0].name() == "./imp".to_string(),
        "the name is the configured string: {:?}",
        importers[0].name()
    );

    let wired = exec_importer_for("./imp", &dir);
    assert!(
        wired.timeout_secs == DEFAULT_PLUGIN_TIMEOUT_SECS,
        "the plugin the host builds carries the default window, got [{}]",
        wired.timeout_secs.to_string()
    );
    assert!(
        wired.argv.len() == 1 && Path::new(&wired.argv[0]) == dir.join("./imp").as_path(),
        "and it is the resolved executable the child is started as, got [{}]",
        wired.argv[0]
    );
    assert!(
        DEFAULT_PLUGIN_TIMEOUT_SECS == 60,
        "the plugin timeout default is 60 s, got {DEFAULT_PLUGIN_TIMEOUT_SECS}"
    );
    remove_scratch("exec_importers_timeout");
}

#[test]
fn a_config_plugin_list_that_is_malformed_refuses_importers_typed() {
    // The typed refusal, host-side: `plugins = 3` reaches [`exec_importers`] as
    // the typed [`ConfigIssue::PluginsNotStrings`] of `transport_cfg` with an
    // EMPTY importer list — no half-read list, no plugin started, no panic.
    let dir = scratch_root().join("exec_importers_malformed");
    create_scratch_dir(&dir);
    match std::fs::write(
        &dir.join(crate::technical::transport_cfg::CONFIG_FILE_NAME.to_string()),
        "plugins = 3\n".to_string(),
    ) {
        Err(reason) => {
            panic!("cannot write the scratch phin.toml: {reason}");
        }
        Ok(_) => {}
    }
    let (importers, issues) = exec_importers(&dir);
    assert!(
        importers.is_empty(),
        "a malformed list hands out NO importers: {:?}",
        importers.len()
    );
    assert!(issues.len() == 1, "exactly the typed complaint: {issues:?}");
    match &issues[0] {
        ConfigIssue::PluginsNotStrings(_) => {}
        other => {
            assert!(
                false,
                "the refusal must stay PluginsNotStrings, got {other:?}"
            );
        }
    }
    remove_scratch("exec_importers_malformed");
}
