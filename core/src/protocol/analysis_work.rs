//! The `analyze` and `report` commands wired into the interpreter — plan item
//! 5.8b, requirement 005 (`doc/architecture/architecture.md`, "Requirements
//! Overview": "Analyses are
//! rendered as Markdown or HTML; PDF and LibreOffice/ODS output is delegated to
//! external converters.").
//!
//! [`interpret::WiredNowhere`] refused `report` and `analyze` with the
//! `plugin-failed` code naming plan item 5.8; this module is what they
//! deferred. [`AnalysisWork`] is the [`interpret::Work`] the production daemon
//! and pipe sessions are handed (see `core/src/main.rs`): it owns the two
//! analysis verbs, drives each through plan 3.3's [`writer`] primitives exactly
//! the way [`crate::protocol::import_work::ImportWork`] drives `import` (the wired-phase
//! precedent `interpret.rs` pins), and delegates EVERY other verb to the
//! untouched [`ImportWork`] (decision 21), so the chain is
//! `AnalysisWork → ImportWork → interpret::WiredNowhere` and the refusal table
//! of that fallback stays the contract it is. The [`interpret::Work`] seam is
//! NOT widened (phase-4 amendment A6 still holds).
//!
//! The command contract is `doc/architecture/core-protocol.md` ("Commands",
//! "Events", "Cancellation") plus the examples this task's payload keys agree
//! with (`core-event-result-report`, `core-command-analyze`,
//! `core-event-result-analyze`):
//!
//! * `analyze` answers ONE `result` whose payload keys are `name`, `year`
//!   (ONLY when a year was given, decision 17) and `tables`, every table the
//!   analysis host's [`analysis_host::json_of_table`] encodes; the built-in
//!   table of the name asked comes first, and the tables the configured
//!   analysis plugins return follow it, in plugin order and never deduplicated
//!   (decision 30).
//! * `list-analyses` answers ONE `result` whose payload key `analyses` holds
//!   the pairs `name` and `source` (`doc/architecture/core-protocol.md`, the
//!   example `core-event-result-list-analyses`): every built-in name in
//!   [`BUILTIN_ANALYSES`] order with the source `builtin`, then every name a
//!   configured analysis plugin declares in lister order with the source
//!   `plugin`, a name BOTH sides names riding exactly once as a built-in
//!   (decision 8). The command reports and routes nothing (decision 10), and a
//!   broken plugin is a `log` warning that costs nothing.
//! * `report` answers ONE `result` whose payload keys are `format`, `year`
//!   (again only when given) and `path`, and writes the rendered document to
//!   `report/<year>.<ext>` — `report/all.<ext>` when no year was given
//!   (decision D-B). The path is RELATIVE to the data directory and the ONE
//!   progress event after the write carries it.
//! * an unknown analysis name and an unknown report format are answered by the
//!   documented `unknown-command` code naming what is known (decision D-H: no
//!   new error code appears — the fixed list `core-protocol.md` ("Events")
//!   names is used unchanged).
//! * a converter that is not installed is a `log` warning PLUS the documented
//!   `converter-missing` code, and NO file is written (decision D-E's
//!   "Missing converters mean missing export formats", `architecture.md`,
//!   "External converters"); a converter that ran and failed is
//!   `plugin-failed`, because an external
//!   process that failed is the same class of failure an importer failing is
//!   (decision 26).
//!
//! What reaches the data directory, and when:
//!
//! * the document is built, converted and only THEN written — a PDF or ODS
//!   conversion that fails leaves no file anywhere, and the export workspace
//!   `report/.phin-export-<process-id>/` (decision 19) is removed again by this
//!   module on every path, so nothing of a conversion outlives the command;
//! * the write itself is `fs_atomic`'s — text through [`fs_atomic::write_atomic`],
//!   bytes through [`fs_atomic::write_atomic_bytes`] (decision 18 keeps
//!   atomicity in one owner) — so a failing write keeps the previous document
//!   and leaves a `<path>.bak` of it;
//! * a cancellation seen BEFORE the write answers the one `cancelled` event and
//!   writes NOTHING (`core-protocol.md` "Cancellation"); the private
//!   [`AnalysisWork::run_report`] takes the stream, so a test can hand it a
//!   stream [`writer::request_cancel`] already set, exactly like the
//!   `import_work.rs` pre-cancelled-stream test pins for the import loop.
//!
//! The overflow convention of plan items 5.2-5.4 (decision 34) survives the
//! wire untouched: an analysis whose money fold exceeded `i64` carries the
//! pinned `overflow` marker cells as TEXT in that row, this module forwards the
//! row exactly as [`analysis_host::json_of_table`] encodes it, and the warning
//! signal a caller would log is [`result::money_sum`] refusing that column with
//! `SumError::NotMoney` — no number is ever dropped, wrapped or guessed at.

use std::path::Path;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::OnceLock;

use proto::command::Command;
use proto::command::command_name;
use proto::event::ErrorReason;
use serde_json::Map;
use serde_json::Value;

use super::import_work::ImportWork;
use super::interpret;
use super::writer;
use super::writer::EventSink;
use crate::domain::category;
use crate::domain::classify::Classification;
use crate::domain::result;
use crate::domain::result::Cell;
use crate::domain::result::Kind;
use crate::domain::result::add_row;
use crate::technical::analyse_cashflow;
use crate::technical::analyse_categories;
use crate::technical::analyse_categories::belongs_to_year;
use crate::technical::analyse_stats;
use crate::technical::analysis_host;
use crate::technical::category_classifier;
use crate::technical::export;
use crate::technical::fs_atomic;
use crate::technical::model_registry;
use crate::technical::model_store;
use crate::technical::render;
use crate::technical::store_sidefiles;
use crate::technical::transport_cfg;
use crate::technical::view;

/// The `level` of every `log` event this module writes: a tree complaint, a
/// plugin-config complaint, a plugin failure and a missing converter are all
/// too important for `info` and too soft for a hard failure.
const LEVEL_WARN: &str = "warning";

/// The subdirectory of the data directory holding the rendered documents
/// (decision D-B, and the `report/` entry `doc/architecture/data-files.md` and
/// `architecture.md` document as GENERATED output).
const REPORT_DIR: &str = "report";

/// The `source` of a built-in analysis name in the `list-analyses` payload
/// (decision 7: an interface is told WHERE a name comes from, never made to
/// guess it).
const SOURCE_BUILTIN: &str = "builtin";

/// The `source` of a name a configured analysis plugin declared
/// ([`analysis_host::list_plugin_analyses`], issue #14).
const SOURCE_PLUGIN: &str = "plugin";

/// The store file holding the category tree, read as TEXT by `list-categories`
/// (`doc/architecture/data-files.md`, section "`categories.csv`"): the file
/// order is the display order, so this verb reads the file and never the
/// derived tree. No shared constant names it (the pattern of `import_work.rs`,
/// which holds its own four), so this module owns this one.
const CATEGORIES_FILE: &str = "categories.csv";

/// The report format the core renders natively as Markdown.
pub const FORMAT_MARKDOWN: &str = "markdown";

/// The report format the core renders natively as HTML.
pub const FORMAT_HTML: &str = "html";

/// The report format delegated to `pandoc`, falling back to LibreOffice
/// (decision D-E).
pub const FORMAT_PDF: &str = "pdf";

/// The report format delegated to LibreOffice alone (decision D-E).
pub const FORMAT_ODS: &str = "ods";

/// The four file extensions of the four formats above. They are NOT the format
/// names: `markdown` writes a `.md` file.
const EXTENSION_MARKDOWN: &str = "md";
const EXTENSION_HTML: &str = "html";
const EXTENSION_PDF: &str = "pdf";
const EXTENSION_ODS: &str = "ods";

/// The four built-in analyses, in the order a report renders them
/// (decision 16: the "Analysis" section of `architecture.md` names exactly
/// these four), and the
/// canonical slugs `analyze` names them with (decision D-C).
pub const BUILTIN_ANALYSES: [&str; 4] = [
    analyse_categories::NAME,
    analyse_cashflow::NAME,
    analyse_stats::NAME_MONTHLY,
    analyse_stats::NAME_BIGGEST,
];

/// The document path of a report, RELATIVE to the data directory, as
/// `(relative path, extension)` (decision D-B): `report/<year>.<ext>`, or
/// `report/all.<ext>` when no year was given (decision 17 — `all` cannot
/// collide with a four-digit year name). An unknown format is the typed
/// `None` the caller answers with the `unknown-command` code; NOTHING about
/// the `report/` directory is decided beyond that point, so a refused format
/// creates no directory at all.
pub fn report_path(format: &str, year: Option<i64>) -> Option<(String, String)> {
    let extension = match format {
        FORMAT_MARKDOWN => EXTENSION_MARKDOWN,
        FORMAT_HTML => EXTENSION_HTML,
        FORMAT_PDF => EXTENSION_PDF,
        FORMAT_ODS => EXTENSION_ODS,
        _ => {
            return None;
        }
    };
    let stem = match year {
        None => "all".to_string(),
        Some(value) => value.to_string(),
    };
    return Some((
        format!("{REPORT_DIR}/{stem}.{extension}"),
        extension.to_string(),
    ));
}

/// The title of the report document: the document's level-1 heading, the year
/// it covers or `all years` when it covers the whole store (decision 17's
/// `all` form again, spelled out where a human reads it).
pub fn report_title(year: Option<i64>) -> String {
    let label = match year {
        None => "all years".to_string(),
        Some(value) => value.to_string(),
    };
    return format!("Phin report {label}");
}

/// The work behind the `analyze` and `report` verbs, plus the whole rest of
/// the command table (`import` through [`ImportWork`], everything else through
/// [`interpret::WiredNowhere`]).
pub struct AnalysisWork {
    /// The data directory of this daemon instance: the store the analyses read
    /// (`transactions.csv`, `annotations.csv`, `overrides.csv`, `rules/`,
    /// `categories.csv`) and the directory the generated documents of `report/`
    /// are written to.
    data_dir: PathBuf,
    /// Every verb but `analyze` and `report` (decision 21: the wrapper keeps
    /// the existing chain intact and changes one line at each injection site).
    fallback: ImportWork,
    /// The test seam for [`export`]'s two converter program names, as
    /// `(office program, pandoc program)`. [`None`] in production, where
    /// [`export::convert`] decides for itself; the missing-converter case has to
    /// be testable without removing programs from `PATH` (planning decision 20,
    /// the `pdf_text::extract_text_with` precedent), and this build has no
    /// `PATH` search of its own.
    program_overrides: Option<(String, String)>,
    /// The CLASSIFIER keys of `phin.toml`, read ONCE at construction
    /// ([`transport_cfg::classifier_or_default`], D17/D18): `model` of `None`
    /// means the view stays rules-and-overrides-only, `threshold` gates the
    /// model score with `>=` (T5, D30).
    classifier_config: transport_cfg::ClassifierConfig,
    /// The TYPED complaints of reading those keys (a malformed key is a
    /// default-plus-complaint, never a refusal): warned — once per session —
    /// through the analysis stream beside the load refusal below.
    classifier_issues: Vec<transport_cfg::ConfigIssue>,
    /// The ONCE-LOADED model of the session ([T5]'s `OnceLock` slot, T11-
    /// amended): the FIRST classifier-using analysis ensures the cache (the
    /// one-time fetch, now HERE and never at start-up — amendment C7) and
    /// loads from it, every later one takes the slot — a cache that cannot be
    /// fetched or a model that cannot be loaded is a WARN of one text, then
    /// rules-and-overrides-only for the WHOLE session, and the session never
    /// refetches or reloads (no per-analyze 470 MB re-read of a cache that is
    /// not there).
    classifier_cell: OnceLock<ClassifierSlot>,
    /// The warn-ONCE token of the slot complaint: the FIRST call that takes it
    /// gets the warning text, every later one gets `None`.
    classifier_warn_cell: OnceLock<()>,
    /// The FETCH seam of T11's first-use download
    /// ([`AnalysisWork::classifier_for`]): [`Some`] replaces the PRODUCTION
    /// fetcher (the ureq route [`model_store::ureq_fetch`], handed to
    /// [`model_store::ensure_model_with`]) so that the first-use fetch — and
    /// its ABSENCE at construction, i.e. at the start of an interface
    /// session — is unit-testable WITHOUT a network
    /// (the `program_overrides` seam's shape, T11's documented choice). The
    /// seam is the FETCHER only: the cache-verification and one-time
    /// semantics stay in [`model_store::ensure_model_with`], which is still
    /// what runs on the seam.
    classifier_fetch_test: Option<
        Arc<
            dyn Fn(&str) -> Result<(Option<u64>, Box<dyn std::io::Read + Send>), String>
                + Send
                + Sync,
        >,
    >,
    /// The ENCODER seam of the issue-#21 tests (the same seam shape as
    /// [`Self::classifier_fetch_test`], T11's documented choice): [`Some`]
    /// replaces the model-backed [`category_classifier::Classifier::load`]
    /// with the ENCODER SEAM constructor
    /// [`category_classifier::Classifier::with_encoder_cached`] against the
    /// SAME id, so a loaded session classifier — its tree-node encode, its
    /// scoring and its sidecar alike — is unit-testable WITHOUT a model file
    /// or a network. Setting it also skips the fetch: there is nothing to
    /// fetch for an encoder that is already handed in. `None` in production,
    /// where the model-backed load route is untouched.
    classifier_encoder_test: Option<Arc<dyn category_classifier::EncoderLike + Send + Sync>>,
}

/// The slot the session's ONE classifier ensure-and-load lands in (T11): the
/// fetched cache plus the loaded model, or the plain-text reason either of
/// them refused (and the session then runs rules-only, D17/D24's warning-and-
/// continue). The download's PROGRESS content is not in here (issue #21,
/// D3-A): it streams LIVE through the session's event sink; only a genuine
/// problem (the ensure or the load refusing) stays text for the warn-once
/// line.
#[derive(Clone)]
struct ClassifierSlot {
    scorer: Option<Arc<dyn category_classifier::CategoryScorer>>,
    warning: Option<String>,
}

impl AnalysisWork {
    /// The analysis work reading from (and writing documents to) the data
    /// directory `data_dir`; every other verb goes to the untouched
    /// `ImportWork` built from the same directory.
    pub fn new(data_dir: PathBuf) -> AnalysisWork {
        let fallback = ImportWork::new(data_dir.to_path_buf());
        // The classifier keys, read ONCE (T5): D17's absent ⇒ off, D18's
        // default threshold, and the typed complaints a malformed key carries
        // — warned once per session through [`AnalysisWork::classifier_for`],
        // NEVER a refusal.
        let (classifier_config, classifier_issues) =
            transport_cfg::classifier_or_default(&data_dir);
        return AnalysisWork {
            data_dir: data_dir,
            fallback: fallback,
            program_overrides: None,
            classifier_config: classifier_config,
            classifier_issues: classifier_issues,
            classifier_cell: OnceLock::new(),
            classifier_warn_cell: OnceLock::new(),
            classifier_fetch_test: None,
            classifier_encoder_test: None,
        };
    }

    /// The session's classifier, ensured, loaded ONCE through the
    /// [`OnceLock`] slot (T11, amendment C7): the FIRST classifier-using
    /// command ensures the model cache — the fetch of a cold cache is THIS
    /// act, not the core start-up's, so the download progress of a ~458 MB
    /// model streams LIVE through the session's event sink (issue #21, D3-A)
    /// instead of in front of a handshake — then loads the model from the
    /// cache, and the tree embeddings travel with the scorer. The SAME
    /// scorer scores every later `analyze`/`report` of the session, and the
    /// session never refetches. The returned `Option<String>` is the warning
    /// the session earns AT MOST ONCE: the slot's ensure or load refusal plus
    /// the typed complaints of a malformed key — NEVER the download's
    /// progress content, which streams LIVE (issue #21, D3-A) — handed to the
    /// FIRST analysis that asks, `None` ever after.
    ///
    /// `cmd` and `sink` (issue #21, D10-B and D3-A): BOTH slow halves of the
    /// load stream LIVE through the `writer::stream_phase(cmd)` sub-streams —
    /// the model DOWNLOAD (one phase per model file, the byte counters of
    /// that file's `Content-Length` with `unit: "bytes"`, milestone `log`
    /// lines when the server promised no size) and the TREE-NODE ENCODE (one
    /// `progress` frame per encoded node, `total` the WHOLE node count known
    /// before the first encode). The phases live inside the ONE `get_or_init`
    /// closure and are dropped when the slot initializes, which is exactly
    /// the OnceLock-once rule: a WARM slot re-runs neither the closure nor
    /// any phase, so a second classifier verb of the session emits no
    /// download and no tree phase at all.
    fn classifier_for(
        &self,
        tree: &category::Tree,
        cmd: &str,
        sink: &mut dyn EventSink,
    ) -> (
        Option<&dyn category_classifier::CategoryScorer>,
        Option<String>,
    ) {
        let slot = self.classifier_cell.get_or_init(|| {
            let id = match category_classifier::enabled(&self.classifier_config) {
                None => {
                    // D17: no model configured ⇒ no model load, no warning.
                    return ClassifierSlot {
                        scorer: None,
                        warning: None,
                    };
                }
                Some(held) => held,
            };
            // T11 (C7): the FETCH lives here, at the session's first
            // classifier use — the cache-verification and one-time semantics
            // of `model_store`'s ensure, unchanged, with the PRODUCTION ureq
            // fetcher (or the test seam). An id the registry does NOT list
            // gets no fetch at all (D24: the start-up already named it): the
            // load below reads `models/<id>` and refuses exactly as before.
            let mut refused: Option<String> = None;
            match model_registry::lookup(&id) {
                None => {}
                Some(spec) => {
                    if self.classifier_encoder_test.is_some() {
                        // The ENCODER seam test of issue #21: an encoder that
                        // is already handed in owes no fetch, and the workspace
                        // gate never touches the network through it.
                    } else {
                        // The DOWNLOAD phase of issue #21 (D2-B, D3-A,
                        // D14-A): the fetch reports LIVE through the sink —
                        // one phase sub-stream per model file, each carrying
                        // that file's OWN byte counters (`unit: "bytes"`, the
                        // monotonic pair promise of the phase), plus one
                        // phase for the milestone `log` lines. A refused
                        // event (a broken sink, a `done`/`total` pair below
                        // the phase's own last number) NEVER aborts the
                        // download — the bytes and the sha256 keep flowing,
                        // the interface just misses that frame. No
                        // `Content-Length` from the server means milestone
                        // lines only, the fallback the brief sanctions.
                        let mut milestone_phase = writer::stream_phase(cmd);
                        let mut file_phases =
                            Vec::<(String, writer::PhaseStream)>::new();
                        let mut on_event = |event: model_store::DownloadEvent| match event {
                            model_store::DownloadEvent::Milestone(text) => {
                                match milestone_phase.log("info", &text, sink) {
                                    Err(_) => {}
                                    Ok(_) => {}
                                }
                            }
                            model_store::DownloadEvent::Bytes {
                                file,
                                done,
                                total,
                            } => {
                                let index = match file_phases
                                    .iter()
                                    .position(|(name, _)| *name == file)
                                {
                                    Some(found) => found,
                                    None => {
                                        file_phases.push((
                                            file.to_string(),
                                            writer::stream_phase(cmd),
                                        ));
                                        file_phases.len() - 1
                                    }
                                };
                                match file_phases[index].1.progress_with_unit(
                                    done as i64,
                                    total as i64,
                                    Some(file.to_string()),
                                    Some("bytes".to_string()),
                                    sink,
                                ) {
                                    Err(_) => {}
                                    Ok(_) => {}
                                }
                            }
                        };
                        let outcome = match &self.classifier_fetch_test {
                            None => model_store::ensure_model_with(
                                &self.data_dir,
                                spec,
                                &mut on_event,
                                &model_store::ureq_fetch,
                            ),
                            Some(fetch) => model_store::ensure_model_with(
                                &self.data_dir,
                                spec,
                                &mut on_event,
                                &**fetch,
                            ),
                        };
                        match outcome {
                            Err(reason) => {
                                // The store's OWN complaint, warn-and-continue —
                                // the SAME semantics as today's load refusal, one
                                // WARN per session, rules-and-overrides-only.
                                refused = Some(format!(
                                    "classifier model download failed: {reason} — classification stays rules-only"
                                ));
                            }
                            Ok(()) => {}
                        }
                    }
                }
            }
            match refused {
                Some(text) => ClassifierSlot {
                    scorer: None,
                    warning: Some(text),
                },
                None => {
                    // The TREE phase of the load (issue #21, D10-B): the
                    // node-encode events go out LIVE through the sink, the
                    // phase dropped when the slot initializes. A refused
                    // encode leaves the events partial — the warning path
                    // below is unchanged.
                    let mut phase = writer::stream_phase(cmd);
                    let mut on_node = |done: usize, total: usize| {
                        match phase.progress(done as i64, total as i64, None, sink) {
                            Err(_) => {}
                            Ok(_) => {}
                        }
                    };
                    match &self.classifier_encoder_test {
                        None => match category_classifier::Classifier::load(
                            &self.data_dir,
                            &id,
                            tree,
                            &mut on_node,
                        ) {
                            Ok(classifier) => ClassifierSlot {
                                scorer: Some(Arc::new(classifier)),
                                warning: None,
                            },
                            Err(reason) => ClassifierSlot {
                                scorer: None,
                                warning: Some(format!(
                                    "classifier model could not be loaded: {reason} — classification stays rules-only"
                                )),
                            },
                        },
                        Some(encoder) => {
                            match category_classifier::Classifier::with_encoder_cached(
                                encoder.to_owned(),
                                tree,
                                &self.data_dir,
                                &id,
                                &mut on_node,
                            ) {
                                Ok(classifier) => ClassifierSlot {
                                    scorer: Some(Arc::new(classifier)),
                                    warning: None,
                                },
                                Err(reason) => ClassifierSlot {
                                    scorer: None,
                                    warning: Some(format!(
                                        "classifier model could not be loaded: {reason} — classification stays rules-only"
                                    )),
                                },
                            }
                        }
                    }
                }
            }
        });
        let warning = {
            // The warn-ONCE of T5's brief, T11- and issue-#21-amended: the
            // typed config complaints of a malformed classifier key AND the
            // slot's ensure or load refusal together — NEVER progress
            // content, which now streams LIVE (D3-A) — handed to the FIRST
            // analysis that asks and never again.
            let mut parts = Vec::<String>::new();
            for issue in self.classifier_issues.iter() {
                parts.push(config_issue_text(issue));
            }
            match &slot.warning {
                None => {}
                Some(text) => parts.push(text.to_string()),
            }
            if parts.len() == 0 {
                None
            } else {
                match self.classifier_warn_cell.set(()) {
                    Ok(()) => Some(parts.join("; ")),
                    Err(()) => None,
                }
            }
        };
        let scorer = match &slot.scorer {
            None => None,
            Some(loaded) => Some(&**loaded as &dyn category_classifier::CategoryScorer),
        };
        return (scorer, warning);
    }

    /// The write every classifier-using read ends with (issue #20, decision
    /// 10): the FULL atomic rewrite of the embedding sidecar, and ONLY when
    /// the read encoded something — the scorer's own `persist_cache` answers
    /// the no-miss case as a no-op. A `None` scorer (no model, D17) persists
    /// nothing and warns nothing.
    ///
    /// The failure is NOT a command failure: the sidecar is regenerable
    /// machine state, and the rows the read already answered stay answered.
    /// The complaint therefore rides the run's OWN warning path (one `log`
    /// line beside the classifier's other warnings, no new event type) and
    /// costs the next run its encoding time — nothing more.
    fn persist_classifier_cache(
        &self,
        scorer: Option<&dyn category_classifier::CategoryScorer>,
        warnings: &mut Vec<String>,
    ) {
        let scorer = match scorer {
            None => {
                return;
            }
            Some(held) => held,
        };
        match scorer.persist_cache() {
            Ok(()) => {
                return;
            }
            Err(text) => {
                warnings.push(format!("classifier embedding cache not saved: {text}"));
            }
        }
    }
}

/// The whole answer of `interpret::Work` for this type: the two analysis verbs
/// are driven through their own command stream, and EVERY other verb falls
/// through to [`ImportWork`] verbatim — which in turn falls through to
/// [`interpret::WiredNowhere`] — so the codes, the `cmd` fields and the
/// plan-item-naming texts of those refusals are exactly what the pinned tests
/// of those two types already assert.
impl interpret::Work for AnalysisWork {
    fn do_command(&mut self, command: Command, sink: &mut dyn EventSink) -> interpret::Answered {
        // The name comes from the command-table row BEFORE the match consumes
        // the command, so the `cmd` field of every event of this verb names the
        // verb without a wire name being spelled here (the rule `interpret::serve`
        // states for the seam).
        let verb = command_name(&command);
        match command {
            Command::Analyze(name, year) => {
                return self.run_analyze(&verb, &name, year, sink);
            }
            Command::ListAnalyses => {
                return self.run_list_analyses(&verb, sink);
            }
            Command::ListCategories => {
                return self.run_list_categories(&verb, sink);
            }
            Command::ListUnclassified(year) => {
                return self.run_list_unclassified(&verb, year, sink);
            }
            Command::Report(format, year) => {
                return self.report_verb(&verb, &format, year, sink);
            }
            other => {
                return self.fallback.do_command(other, sink);
            }
        }
    }
}

// ---------------------------------------------------------------------------
// What one run of the analyses produced (built-ins first, plugins appended)
// ---------------------------------------------------------------------------

/// The tables of one `analyze` run, plus everything the command has to say
/// about them before its terminal event.
struct AnalysisRun {
    /// The tables, built-in first and then the plugin tables in plugin order
    /// (decision 30: appended, never merged, never deduplicated).
    tables: Vec<result::Table>,
    /// The warnings the command logs through its own stream: a plugin-config
    /// complaint, a `categories.csv` complaint, the rule categories the tree
    /// does not name, and every analysis plugin failure.
    warnings: Vec<String>,
    /// Whether the name asked for names one of the built-in analyses: the
    /// `unknown analysis` refusal is pinned to the case where NOTHING produced
    /// a table, so a plugin-only analysis still answers (decision D-H, and the
    /// no-probe rule of decision 22).
    built_in: bool,
}

/// The rendered report: the tables in document order, BOTH document forms
/// built exactly ONCE (brief step 2c — a PDF conversion reads the very HTML the
/// `html` format writes), and the warnings of the run. The level-1 heading the
/// two forms carry is [`report_title`] of the year (or its `all years` form).
struct ReportDocument {
    /// The tables in the order they are rendered (decision 16).
    tables: Vec<result::Table>,
    /// The Markdown document form of `title` plus `tables`.
    markdown: String,
    /// The complete HTML document form of the same.
    html: String,
    /// The warnings of the run, in the order they are logged.
    warnings: Vec<String>,
}

/// The table of one built-in analysis, [`None`] for a name the built-ins do not
/// name (which is what makes a plugin-only analysis work: the caller then asks
/// the plugins and answers whatever they return).
fn built_in_table(
    name: &str,
    entries: &Vec<view::Entry>,
    tree: &category::Tree,
    year: Option<i64>,
) -> Option<result::Table> {
    if name == analyse_categories::NAME {
        return Some(analyse_categories::income_expense_by_category(
            entries, tree, year,
        ));
    }
    if name == analyse_cashflow::NAME {
        return Some(analyse_cashflow::cash_flow(entries, year));
    }
    if name == analyse_stats::NAME_MONTHLY {
        return Some(analyse_stats::monthly_stats(entries, year));
    }
    if name == analyse_stats::NAME_BIGGEST {
        return Some(analyse_stats::biggest_spendings(
            entries,
            year,
            analyse_stats::TOP_DEFAULT,
        ));
    }
    return None;
}

/// The complaints of the store the analyses read, in the order they are logged:
/// every plugin-config complaint of `phin.toml`, every `categories.csv`
/// complaint, then the single warning naming the rule categories the tree does
/// not know (plan 5.8: a rules file naming a category the user never defined, or
/// a missing `categories.csv`, is a warning and the analyses still run — every
/// unclassifiable row collapses into the `unknown` row (decision 12)).
fn store_warnings(
    issues: &Vec<transport_cfg::ConfigIssue>,
    tree_complaints: &Vec<String>,
    unknown_paths: &Vec<String>,
) -> Vec<String> {
    let mut warnings = Vec::<String>::new();
    for issue in issues.iter() {
        warnings.push(config_issue_text(issue));
    }
    for complaint in tree_complaints.iter() {
        warnings.push(complaint.to_string());
    }
    if unknown_paths.len() > 0 {
        warnings.push(format!(
            "rules name categories the tree does not: {unknown_paths:?}"
        ));
    }
    return warnings;
}

// ---------------------------------------------------------------------------
// The `analyze` verb
// ---------------------------------------------------------------------------

impl AnalysisWork {
    /// Everything one `analyze name` run produced: the built-in table of that
    /// name when it has one, and the tables of EVERY configured analysis plugin
    /// asked for the same name (decision 22: there is no probe step, so every
    /// name goes to every plugin and a plugin answering `end` with no table
    /// simply declines).
    ///
    /// `cmd` and `sink` (issue #21): the session classifier streams its TREE
    /// phase through [`AnalysisWork::classifier_for`], and the per-text
    /// SCORING phase streams through the `report` of the one `read_view_with`
    /// call — the pair `(done, total)` the batch itself supplies, so the phase
    /// frames exactly one `progress` per still-`Unknown` text.
    fn analyse_by_name(
        &self,
        name: &str,
        year: Option<i64>,
        cmd: &str,
        sink: &mut dyn EventSink,
    ) -> AnalysisRun {
        // The TREE first (T5): the classifier is loaded against it, and the
        // view then reads WITH the model — the tree read itself is unchanged.
        let (tree, tree_complaints) = analyse_categories::category_tree_at(&self.data_dir);
        let (classifier, classifier_warning) = self.classifier_for(&tree, cmd, sink);
        // The SCORING phase (issue #21, D1-A/D8-A): the phase runs through
        // the ONE batch of `read_view_with`; a `None` classifier (or a store
        // with no `Unknown` row) never fires the callback, so NO scoring
        // lines are written — the total-0 shape of the writer's rule.
        let mut scoring = writer::stream_phase(cmd);
        let mut report = |done: usize, total: usize| {
            // The `(done, total)` pair comes from the batch itself and is
            // monotonic by construction; a refusal here would be a bug of
            // the pair, never a reason to stop a read that is half answered.
            match scoring.progress(done as i64, total as i64, None, sink) {
                Err(_) => {}
                Ok(_) => {}
            }
        };
        let view = view::read_view_with(
            &self.data_dir,
            classifier,
            self.classifier_config.threshold,
            Some(&mut report),
        );
        let (plugins, issues) = analysis_host::analysis_plugins_from_config(&self.data_dir);
        let mut warnings = store_warnings(
            &issues,
            &tree_complaints,
            &analyse_categories::unknown_category_paths(&view.entries, &tree),
        );
        match classifier_warning {
            None => {}
            Some(text) => warnings.push(text),
        }
        // The sidecar rewrite of THIS read (issue #20, decision 10): after
        // the view consumed the batch, before the warnings ride out.
        self.persist_classifier_cache(classifier, &mut warnings);
        let built_in = built_in_table(name, &view.entries, &tree, year);
        // Whether the name asked for is one of the built-ins: recorded BEFORE
        // the table itself moves into the table list.
        let built_in_matched = match &built_in {
            None => false,
            Some(_) => true,
        };
        let requested = vec![name.to_string()];
        let (plugin_tables, plugin_warnings) =
            analysis_host::run_plugin_analyses(&plugins, &requested, &view.entries, &tree, year);
        for warning in plugin_warnings.iter() {
            warnings.push(warning.to_string());
        }
        let mut tables = Vec::<result::Table>::new();
        match built_in {
            None => {}
            Some(table) => {
                tables.push(table);
            }
        }
        tables.extend(plugin_tables);
        return AnalysisRun {
            tables: tables,
            warnings: warnings,
            built_in: built_in_matched,
        };
    }

    /// Drive the WHOLE `analyze` command through its own command stream: one
    /// `progress` per table (no `file`, the tables are not files) and ONE
    /// `result` whose payload is the doc's `core-event-result-analyze` shape —
    /// `name`, `year` only when a year was given (decision 17), `tables`.
    fn run_analyze(
        &self,
        verb: &str,
        name: &str,
        year: Option<i64>,
        sink: &mut dyn EventSink,
    ) -> interpret::Answered {
        let run = self.analyse_by_name(name, year, verb, sink);
        // The refusal of a name NOTHING produced a table for comes BEFORE the
        // stream exists, because it is the interpreter's `AnswerWith` route that
        // writes the ONE `error` event (decision D-H, and the doc's own rule:
        // "an unknown analysis name is answered with an error event whose code is
        // unknown-command and whose text names the name and the known analyses").
        //
        // The warnings such a run collected (a malformed `analysis_plugins` key,
        // an unreadable `categories.csv`) are dropped with the run, and that is
        // the honest shape of the case: there is no stream to log them through
        // once the command is refused, the `text` of the refusal is pinned by
        // `core-protocol.md`, and no stream may be opened whose terminal event
        // then never lands.
        if !run.built_in && run.tables.len() == 0 {
            let known = BUILTIN_ANALYSES.join(", ");
            return interpret::Answered::AnswerWith(
                ErrorReason::UnknownCommand,
                format!("unknown analysis: {name} (built-ins: {known})"),
            );
        }
        let mut stream = writer::start(verb.to_string(), 0);
        for warning in run.warnings.iter() {
            log_line(
                &mut stream,
                sink,
                LEVEL_WARN.to_string(),
                warning.to_string(),
            );
        }
        // The TABLES phase (issue #21, D13-A): the per-table progress moved
        // from the command stream onto a phase sub-stream whose `total` the
        // run KNOWS — the frames are the very `progress` lines the verb wrote
        // through `writer::progress(verb, done, total)` before, and the
        // command stream now only logs, succeeds and fails.
        let mut tables_phase = writer::stream_phase(verb);
        let tables_total = run.tables.len() as i64;
        let mut table_index = 0usize;
        for _table in run.tables.iter() {
            let done = table_index as i64 + 1;
            table_index = table_index + 1;
            match tables_phase.progress(done, tables_total, None, sink) {
                Err(reason) => {
                    // The phase itself refused the event (a `done`/`total`
                    // pair that repeats, goes backwards or overshoots —
                    // neither reachable here by construction, answered
                    // typed rather than assumed).
                    match writer::fail(
                        &mut stream,
                        sink,
                        ErrorReason::Io,
                        write_refusal_text(reason),
                    ) {
                        Err(_) => {}
                        Ok(_) => {}
                    }
                    return interpret::Answered::EndedWith;
                }
                Ok(_) => {}
            }
        }
        let mut payload = Map::<String, Value>::new();
        payload.insert("name".to_string(), Value::String(name.to_string()));
        match year {
            None => {}
            Some(value) => {
                payload.insert("year".to_string(), number_of(value));
            }
        }
        payload.insert("tables".to_string(), tables_of(&run.tables));
        match writer::succeed(&mut stream, sink, &payload) {
            Err(_) => {}
            Ok(_) => {}
        }
        return interpret::Answered::EndedWith;
    }
}

// ---------------------------------------------------------------------------
// The `list-analyses` verb
// ---------------------------------------------------------------------------

impl AnalysisWork {
    /// Drive `list-analyses` through its own command stream: the built-in
    /// analysis names in [`BUILTIN_ANALYSES`] order, followed by the names the
    /// configured analysis plugins declare in lister order, as the ONE `result`
    /// whose payload is the doc's `core-event-result-list-analyses` shape — the
    /// `analyses` array of `{"name","source"}` objects (decision 7).
    ///
    /// The command REPORTS and ROUTES NOTHING (decision 10): dispatch stays
    /// exactly as decision 22 has it, and the declared names are advisory — a
    /// plugin that declares nothing loses nothing. A malformed
    /// `analysis_plugins` key, a plugin that cannot be started, and a plugin
    /// that answers the listing request wrongly are each ONE `log` warning, and
    /// the command still answers its ONE `result`: a broken plugin must never
    /// cost the user the list of the names they DO have.
    fn run_list_analyses(&self, verb: &str, sink: &mut dyn EventSink) -> interpret::Answered {
        let (plugins, issues) = analysis_host::analysis_plugins_from_config(&self.data_dir);
        let (declared, lister_warnings) = analysis_host::list_plugin_analyses(&plugins);
        // The complaints of THIS run: every plugin-config complaint of
        // `phin.toml` first — the `{:?}` of the typed issue, this module's
        // listing of a config problem never reaching the CLI's rendering —
        // then every lister complaint, each naming its plugin. Neither kind is
        // a failure: the command answers whatever names it has.
        let mut warnings = Vec::<String>::new();
        for issue in issues.iter() {
            warnings.push(format!("config: {issue:?}"));
        }
        for warning in lister_warnings.iter() {
            warnings.push(format!("analyses: {warning}"));
        }
        // The listed names: the built-ins first, then the declared names in the
        // lister's own order, DEDUPLICATED (decision 8: a name the built-ins
        // also name rides once, as a built-in) and a name TWO plugins declare
        // also rides once, the FIRST occurrence winning (the plugin section
        // stays free of its own duplicates).
        let mut rows = Vec::<(String, String)>::new();
        for name in BUILTIN_ANALYSES.iter() {
            rows.push((name.to_string(), SOURCE_BUILTIN.to_string()));
        }
        for declared in declared.iter() {
            let mut listed = false;
            for (known, _source) in rows.iter() {
                if known == declared {
                    listed = true;
                    break;
                }
            }
            if listed {
                continue;
            }
            rows.push((declared.to_string(), SOURCE_PLUGIN.to_string()));
        }
        // The `total` the stream promises: one item per listed name. NO
        // `progress` line is written — the listing is one atomic read of the
        // plugin configuration and the plugin children — and `writer` allows a
        // `total` larger than the items actually reported (the `log` events
        // below are the only way this stream has fewer items than it counted).
        let mut stream = writer::start(verb.to_string(), rows.len() as i64);
        for warning in warnings.iter() {
            log_line(
                &mut stream,
                sink,
                LEVEL_WARN.to_string(),
                warning.to_string(),
            );
        }
        let mut entries = Vec::<Value>::new();
        for (name, source) in rows.iter() {
            let mut entry = Map::<String, Value>::new();
            entry.insert("name".to_string(), Value::String(name.to_string()));
            entry.insert("source".to_string(), Value::String(source.to_string()));
            entries.push(Value::Object(entry));
        }
        let mut payload = Map::<String, Value>::new();
        payload.insert("analyses".to_string(), Value::Array(entries));
        match writer::succeed(&mut stream, sink, &payload) {
            Err(_) => {}
            Ok(_) => {}
        }
        return interpret::Answered::EndedWith;
    }
}

// ---------------------------------------------------------------------------
// The `list-categories` and `list-unclassified` verbs
// ---------------------------------------------------------------------------

impl AnalysisWork {
    /// Drive `list-categories` through its own command stream: the ONE `result`
    /// whose payload is the doc's `core-event-result-list-categories` shape —
    /// the `tables` array holding exactly one table, `categories`, whose columns
    /// are `parent` and `name` (both `text`).
    ///
    /// The rows are read from the RAW FILE through
    /// [`store_sidefiles::read_categories`], never from the derived
    /// [`category::Tree`], because `doc/architecture/data-files.md` fixes the
    /// file order as the display order ([`category::from_csv`] would fold a
    /// hand-edited file into its own node order).
    ///
    /// A `categories.csv` that is not there, unreadable or corrupt is a
    /// header-only table and ONE `log` warning per complaint — the same
    /// warning-and-carry treatment [`crate::technical::analyse_categories`]'
    /// empty tree gets — and an unknown name of the store is unaffected: this
    /// verb reads nothing but one file.
    fn run_list_categories(&self, verb: &str, sink: &mut dyn EventSink) -> interpret::Answered {
        let path = self.data_dir.join(CATEGORIES_FILE);
        let (text, complaint) = read_optional_text(&path);
        let mut warnings = Vec::<String>::new();
        match &complaint {
            None => {}
            Some(shown) => warnings.push(shown.to_string()),
        }
        let (_lines, rows, errors) = store_sidefiles::read_categories(&text);
        for failure in errors.iter() {
            warnings.push(format!("categories.csv: {failure:?}"));
        }
        let mut table = result::table(
            "categories",
            &[("parent", Kind::Text), ("name", Kind::Text)],
        );
        for row in rows.iter() {
            let cells = vec![
                Cell::Text(row.parent().to_string()),
                Cell::Text(row.name().to_string()),
            ];
            match add_row(&mut table, cells) {
                Err(why) => {
                    warnings.push(format!("categories.csv: a row was refused: {why:?}"));
                }
                Ok(()) => {}
            }
        }
        // The `total` the stream promises: one item per listed row. NO
        // `progress` line is written — the listing is one atomic read of one
        // file (the shape `run_list_analyses` pins).
        let mut stream = writer::start(verb.to_string(), table.rows.len() as i64);
        for warning in warnings.iter() {
            log_line(
                &mut stream,
                sink,
                LEVEL_WARN.to_string(),
                warning.to_string(),
            );
        }
        let mut payload = Map::<String, Value>::new();
        payload.insert("tables".to_string(), tables_of(&vec![table]));
        match writer::succeed(&mut stream, sink, &payload) {
            Err(_) => {}
            Ok(_) => {}
        }
        return interpret::Answered::EndedWith;
    }

    /// Drive `list-unclassified` through its own command stream: the ONE
    /// `result` whose payload is the doc's `core-event-result-list-unclassified`
    /// shape — the `tables` array holding exactly one table, `unclassified` —
    /// whose rows are the entries whose classification resolved to
    /// [`Classification::Unknown`] AFTER the model layer, i.e. the view read
    /// WITH the session's classifier ([`AnalysisWork::classifier_for`], T5, D30)
    /// and the threshold of D18.
    ///
    /// The `year` filter is the one year filter of the analyses
    /// ([`analyse_categories::belongs_to_year`]), and a year that holds no
    /// unclassified entry answers a header-only table — a `result`, never an
    /// error (the edge case of the plan: the interface asks for the year's
    /// prompt cases and gets none, which is not a failure).
    ///
    /// The rows are sorted by date and then by `id`, the doc's order; the store
    /// order is not the display order here, because the point of the table is a
    /// stable prompt list the user can walk through top to bottom.
    fn run_list_unclassified(
        &self,
        verb: &str,
        year: Option<i64>,
        sink: &mut dyn EventSink,
    ) -> interpret::Answered {
        // The TREE first, the model view SECOND (T5, exactly as in
        // `analyse_by_name`): the classifier is loaded against the tree, and the
        // UNCLASSIFIED set is only complete with the model's say included.
        let (tree, tree_complaints) = analyse_categories::category_tree_at(&self.data_dir);
        let (classifier, classifier_warning) = self.classifier_for(&tree, verb, sink);
        // The SCORING phase (issue #21, D8-A), exactly as in `analyse_by_name`.
        let mut scoring = writer::stream_phase(verb);
        let mut report = |done: usize, total: usize| match scoring.progress(
            done as i64,
            total as i64,
            None,
            sink,
        ) {
            Err(_) => {}
            Ok(_) => {}
        };
        let view = view::read_view_with(
            &self.data_dir,
            classifier,
            self.classifier_config.threshold,
            Some(&mut report),
        );
        let mut warnings = Vec::<String>::new();
        for complaint in tree_complaints.iter() {
            warnings.push(complaint.to_string());
        }
        match classifier_warning {
            None => {}
            Some(text) => warnings.push(text),
        }
        // The sidecar rewrite of THIS read (issue #20, decision 10).
        self.persist_classifier_cache(classifier, &mut warnings);
        let mut unclassified = Vec::<&view::Entry>::new();
        for entry in view.entries.iter() {
            if entry.category != Classification::Unknown {
                continue;
            }
            if !belongs_to_year(&entry.transaction.date, year) {
                continue;
            }
            unclassified.push(entry);
        }
        unclassified.sort_by(|left, right| -> std::cmp::Ordering {
            return (left.transaction.date.as_str(), left.transaction.id.as_str()).cmp(&(
                &right.transaction.date.as_str(),
                &right.transaction.id.as_str(),
            ));
        });
        let mut table = result::table(
            "unclassified",
            &[
                ("id", Kind::Text),
                ("date", Kind::Date),
                ("amount", Kind::Money),
                ("currency", Kind::Text),
                ("description", Kind::Text),
                ("counterparty", Kind::Text),
            ],
        );
        for entry in unclassified.iter() {
            let cells = vec![
                Cell::Text(entry.transaction.id.to_string()),
                Cell::Date(entry.transaction.date.to_string()),
                Cell::Money(entry.transaction.money.amount),
                Cell::Text(entry.transaction.money.currency.to_string()),
                Cell::Text(entry.transaction.description.to_string()),
                Cell::Text(entry.transaction.counterparty.to_string()),
            ];
            match add_row(&mut table, cells) {
                Err(why) => {
                    warnings.push(format!("the unclassified row was refused: {why:?}"));
                }
                Ok(()) => {}
            }
        }
        // The `total` the stream promises: one item per listed entry, NO
        // `progress` line (the listing is one atomic read of the view).
        let mut stream = writer::start(verb.to_string(), table.rows.len() as i64);
        for warning in warnings.iter() {
            log_line(
                &mut stream,
                sink,
                LEVEL_WARN.to_string(),
                warning.to_string(),
            );
        }
        let mut payload = Map::<String, Value>::new();
        // The doc's `core-event-result-list-unclassified` line echoes the `year`
        // the command asked for, exactly as `analyze` and `report` echo theirs
        // (`run_analyze_by_name` above); a listing with no year asked for carries
        // NO `year` key at all.
        match year {
            None => {}
            Some(value) => {
                payload.insert("year".to_string(), number_of(value));
            }
        }
        payload.insert("tables".to_string(), tables_of(&vec![table]));
        match writer::succeed(&mut stream, sink, &payload) {
            Err(_) => {}
            Ok(_) => {}
        }
        return interpret::Answered::EndedWith;
    }
}

// ---------------------------------------------------------------------------
// The `report` verb
// ---------------------------------------------------------------------------

impl AnalysisWork {
    /// The `report` command, part one: the FORMAT decision first (an unknown
    /// format is answered on the interpreter's `AnswerWith` route, and NOTHING
    /// of the `report/` directory is created for it), then the whole document
    /// built once, then the stream of the command.
    fn report_verb(
        &self,
        verb: &str,
        format: &str,
        year: Option<i64>,
        sink: &mut dyn EventSink,
    ) -> interpret::Answered {
        // (the extension of the pair is the extension the doc's example path
        // ends in; the caller reads it back out of the relative path, and the
        // pinned `report_path` test of plan item 5.8b checks the pair.)
        let (relative, _) = match report_path(format, year) {
            None => {
                return interpret::Answered::AnswerWith(
                    ErrorReason::UnknownCommand,
                    format!("unknown report format: {format} (markdown, html, pdf, ods)"),
                );
            }
            Some(held) => held,
        };
        let document = self.build_report(year, verb, sink);
        // The `total` the stream promises lives on the TABLES phase (issue
        // #21, D13-A): one item per rendered table PLUS the one write the
        // report ends with (which is why exactly one further progress event
        // names the file). The command stream only logs, succeeds, fails and
        // keeps the cancel rule.
        let mut stream = writer::start(verb.to_string(), 0);
        let mut tables_phase = writer::stream_phase(verb);
        return self.run_report(
            &mut stream,
            &mut tables_phase,
            sink,
            &document,
            format,
            year,
            &relative,
        );
    }

    /// The report document of one year: the four built-in analyses in
    /// [`BUILTIN_ANALYSES`] order, then the tables of the configured analysis
    /// plugins (asked for those same four names, in config order and never
    /// deduplicated — decisions 16 and 30), rendered as BOTH document forms
    /// once. The tables of an empty year are four header-only tables: a report
    /// of a year that holds nothing is a valid document, not an error.
    ///
    /// `cmd` and `sink` (issue #21): the tree phase of the classifier load
    /// and the per-text scoring phase stream through them, exactly as in
    /// `analyse_by_name`.
    fn build_report(
        &self,
        year: Option<i64>,
        cmd: &str,
        sink: &mut dyn EventSink,
    ) -> ReportDocument {
        // The TREE first, the model view SECOND (T5, as in `analyse_by_name`).
        let (tree, tree_complaints) = analyse_categories::category_tree_at(&self.data_dir);
        let (classifier, classifier_warning) = self.classifier_for(&tree, cmd, sink);
        // The SCORING phase (issue #21, D8-A), exactly as in `analyse_by_name`.
        let mut scoring = writer::stream_phase(cmd);
        let mut report = |done: usize, total: usize| match scoring.progress(
            done as i64,
            total as i64,
            None,
            sink,
        ) {
            Err(_) => {}
            Ok(_) => {}
        };
        let view = view::read_view_with(
            &self.data_dir,
            classifier,
            self.classifier_config.threshold,
            Some(&mut report),
        );
        let (plugins, issues) = analysis_host::analysis_plugins_from_config(&self.data_dir);
        let mut tables = Vec::<result::Table>::new();
        for name in BUILTIN_ANALYSES.iter() {
            match built_in_table(name, &view.entries, &tree, year) {
                None => {}
                Some(table) => {
                    tables.push(table);
                }
            }
        }
        let names: Vec<String> = BUILTIN_ANALYSES
            .iter()
            .map(|held| held.to_string())
            .collect();
        let (plugin_tables, plugin_warnings) =
            analysis_host::run_plugin_analyses(&plugins, &names, &view.entries, &tree, year);
        tables.extend(plugin_tables);
        let mut warnings = store_warnings(
            &issues,
            &tree_complaints,
            &analyse_categories::unknown_category_paths(&view.entries, &tree),
        );
        match classifier_warning {
            None => {}
            Some(text) => warnings.push(text),
        }
        // The sidecar rewrite of THIS read (issue #20, decision 10): the
        // report reads the view exactly like `analyze` does.
        self.persist_classifier_cache(classifier, &mut warnings);
        for warning in plugin_warnings.iter() {
            warnings.push(warning.to_string());
        }
        let title = report_title(year);
        let mut references = Vec::<&result::Table>::new();
        for table in tables.iter() {
            references.push(table);
        }
        let markdown = render::markdown_document(&title, &references);
        let html = render::html_document(&title, &references);
        return ReportDocument {
            tables: tables,
            markdown: markdown,
            html: html,
            warnings: warnings,
        };
    }

    /// Drive the WHOLE rest of the `report` command through `stream`: log every
    /// warning, answer the one `cancelled` event if a cancel was already asked
    /// for (BEFORE a byte of the document reaches the data directory), report
    /// one `progress` per rendered table, convert when the format needs a
    /// converter, write the document ONCE atomically, report the write with the
    /// `file` field, and end with the doc's `core-event-result-report` payload
    /// (`format`, `year` only when given, `path`).
    ///
    /// It takes the stream so that the cancel branch is reachable by a test at
    /// all — the daemon reads one line, runs the whole command, then reads the
    /// next (phase-4 amendment A6), so the only way to see a cancel mid-command
    /// is the stream a test pre-cancels with [`writer::request_cancel`].
    fn run_report(
        &self,
        stream: &mut writer::CommandStream,
        tables_phase: &mut writer::PhaseStream,
        sink: &mut dyn EventSink,
        document: &ReportDocument,
        format: &str,
        year: Option<i64>,
        relative: &str,
    ) -> interpret::Answered {
        for warning in document.warnings.iter() {
            log_line(stream, sink, LEVEL_WARN.to_string(), warning.to_string());
        }
        if writer::cancel_requested(stream) {
            // "Cancellation": the one `cancelled` event, the partial result
            // discarded. NOTHING was written, because nothing is written before
            // this point (the document text is only in memory so far).
            match writer::cancel(stream, sink) {
                Err(_) => {}
                Ok(_) => {}
            }
            return interpret::Answered::EndedWith;
        }
        // The TABLES-AND-WRITE phase (issue #21, D13-A): the very frames the
        // verb wrote through `writer::progress` before — one per rendered
        // table, the last one naming the written file — now on the phase
        // whose `total` is tables plus the one write.
        let tables_total = 1 + (document.tables.len() as i64);
        let mut table_index = 0usize;
        for _table in document.tables.iter() {
            let done = table_index as i64 + 1;
            table_index = table_index + 1;
            match tables_phase.progress(done, tables_total, None, sink) {
                Err(reason) => {
                    match writer::fail(stream, sink, ErrorReason::Io, write_refusal_text(reason)) {
                        Err(_) => {}
                        Ok(_) => {}
                    }
                    return interpret::Answered::EndedWith;
                }
                Ok(_) => {}
            }
        }
        let target = self.data_dir.join(relative);
        // The bytes of the document. The two text formats are the DOCUMENT forms
        // of plan item 5.6 (a report is a document, not a bare table fragment —
        // and the PDF conversion reads the very HTML the `html` format writes);
        // the two binary formats need the export delegation of plan item 5.7.
        let delegated = export_target(format);
        let rendered = match delegated {
            None => {
                match format {
                    FORMAT_MARKDOWN => Rendered::Text(document.markdown.to_string()),
                    FORMAT_HTML => Rendered::Text(document.html.to_string()),
                    other => {
                        // Unreachable through [`report_verb`]: [`report_path`]
                        // refused every format that is not one of the four, and
                        // [`export_target`] answers the two delegated ones.
                        // Answered typed, never a panic.
                        return interpret::Answered::AnswerWith(
                            ErrorReason::UnknownCommand,
                            format!("unknown report format: {other} (markdown, html, pdf, ods)"),
                        );
                    }
                }
            }
            Some(exported) => {
                match self.convert_export(exported, document, &target) {
                    Ok(bytes) => Rendered::Bytes(bytes),
                    Err(outcome) => {
                        match outcome {
                            ConvertFailure::Missing(hint) => {
                                // "Missing converters mean missing export
                                // formats" (`architecture.md`, "External
                                // converters"): the warning
                                // goes out first, then the documented code, and
                                // NO FILE is written.
                                log_line(stream, sink, LEVEL_WARN.to_string(), hint.to_string());
                                return interpret::Answered::AnswerWith(
                                    ErrorReason::ConverterMissing,
                                    format!("no {format} output: {hint}"),
                                );
                            }
                            ConvertFailure::RanAndFailed(complaint) => {
                                // Decision 26: a converter IS an external
                                // process, the same class as a plugin, and the
                                // the documented codes name no other code for
                                // it than `plugin-failed`.
                                return interpret::Answered::AnswerWith(
                                    ErrorReason::PluginFailed,
                                    complaint,
                                );
                            }
                            ConvertFailure::Io(reason) => {
                                return interpret::Answered::AnswerWith(ErrorReason::Io, reason);
                            }
                        }
                    }
                }
            }
        };
        // The write, and only now: nothing at all reached the data directory
        // before this point (decision 18: the text formats through
        // `write_atomic`, the byte formats through `write_atomic_bytes`).
        let written = match &rendered {
            Rendered::Text(text) => write_document_text(&target, text),
            Rendered::Bytes(bytes) => write_document_bytes(&target, bytes),
        };
        match written {
            Err(complaint) => {
                return interpret::Answered::AnswerWith(ErrorReason::Io, complaint);
            }
            Ok(_) => {}
        }
        match tables_phase.progress(tables_total, tables_total, Some(relative.to_string()), sink) {
            Err(reason) => {
                match writer::fail(stream, sink, ErrorReason::Io, write_refusal_text(reason)) {
                    Err(_) => {}
                    Ok(_) => {}
                }
                return interpret::Answered::EndedWith;
            }
            Ok(_) => {}
        }
        let mut payload = Map::<String, Value>::new();
        payload.insert("format".to_string(), Value::String(format.to_string()));
        match year {
            None => {}
            Some(value) => {
                payload.insert("year".to_string(), number_of(value));
            }
        }
        payload.insert("path".to_string(), Value::String(relative.to_string()));
        match writer::succeed(stream, sink, &payload) {
            Err(_) => {}
            Ok(_) => {}
        }
        return interpret::Answered::EndedWith;
    }

    /// Run the delegated conversion of plan item 5.7 for one binary format,
    /// inside the per-run export workspace of decision 19 (the
    /// `report/.phin-export-<process-id>` directory next to the target), and
    /// REMOVE that workspace again on every path, so a report leaves no
    /// workspace of its own behind — `export` cleans the intermediates and the
    /// produced file, this module cleans the directory that held them.
    fn convert_export(
        &self,
        target: export::Target,
        document: &ReportDocument,
        path: &Path,
    ) -> Result<Vec<u8>, ConvertFailure> {
        let workspace = export_workspace(path);
        match std::fs::create_dir_all(&workspace) {
            Err(reason) => {
                let shown = workspace.to_string_lossy().to_string();
                return Err(ConvertFailure::Io(format!(
                    "cannot create the export workspace {shown}: {reason}"
                )));
            }
            Ok(_) => {}
        }
        let converted = match &self.program_overrides {
            None => export::convert(target, &document.markdown, &document.html, &workspace),
            Some((office, pandoc)) => export::convert_with(
                office,
                pandoc,
                target,
                &document.markdown,
                &document.html,
                &workspace,
            ),
        };
        // The workspace directory itself belongs to this command (decision 19),
        // and `export` deliberately leaves it to its caller: gone again here,
        // best effort, whichever way the conversion went.
        match std::fs::remove_dir_all(&workspace) {
            Err(_) => {}
            Ok(_) => {}
        }
        let outcome = match converted {
            Ok(held) => {
                return Ok(held);
            }
            Err(reason) => reason,
        };
        return match outcome {
            export::ConvertError::ConverterMissing(hint) => Err(ConvertFailure::Missing(hint)),
            export::ConvertError::Failed(complaint) => Err(ConvertFailure::RanAndFailed(complaint)),
            export::ConvertError::Io(reason) => Err(ConvertFailure::Io(reason)),
        };
    }
}

/// How a report format reaches the data directory: one of the two text
/// documents the core renders itself, or the bytes a converter produced.
/// The pair with [`export_target`] is what decides which of the two an
/// extension is written with ([`fs_atomic::write_atomic`] for the first,
/// [`fs_atomic::write_atomic_bytes`] for the second, decision 18).
enum Rendered {
    /// The Markdown or HTML document text of plan item 5.6.
    Text(String),
    /// The PDF or ODS bytes of plan item 5.7's delegation.
    Bytes(Vec<u8>),
}

/// Why the delegated conversion of a report produced no bytes, as the caller
/// sees it: the three variants of [`export::ConvertError`] mapped onto the
/// documented code each of them deserves (decision 26 for a converter that ran
/// and failed, the warning-plus-`converter-missing` of D-E for a converter that
/// is not installed).
enum ConvertFailure {
    /// Neither converter this target can use is installed; the string is the
    /// human [`export::converter_hint`] text.
    Missing(String),
    /// A converter ran and failed; the string is the converter's own message.
    RanAndFailed(String),
    /// The plumbing around the conversion failed; the string is its text.
    Io(String),
}

/// The export [`export::Target`] a report format is delegated to, [`None`] for
/// the two formats the core renders itself. The pair with [`report_path`] and
/// [`report_title`] is the whole format vocabulary of this verb.
fn export_target(format: &str) -> Option<export::Target> {
    if format == FORMAT_PDF {
        return Some(export::Target::Pdf);
    }
    if format == FORMAT_ODS {
        return Some(export::Target::Ods);
    }
    return None;
}

/// The per-run export workspace of decision 19: `.phin-export-<process id>`
/// below the ABSOLUTE directory the document itself is written into (LibreOffice
/// is handed plain path arguments, so the workspace has to be reachable as an
/// absolute path; `export::convert_with` canonicalizes it anyway).
fn export_workspace(target: &Path) -> PathBuf {
    let parent = match target.parent() {
        None => PathBuf::from("."),
        Some(held) => held.to_path_buf(),
    };
    let absolute = match std::path::absolute(&parent) {
        Err(_) => parent,
        Ok(held) => held,
    };
    return absolute.join(format!(".phin-export-{}", std::process::id()));
}

/// Write the document text once, atomically, keeping the previous version as
/// `<path>.bak` (decision D-B's "rewritten in place"). A failure is the text
/// the `io` code names.
fn write_document_text(path: &Path, text: &str) -> Result<(), String> {
    match fs_atomic::write_atomic(path, text) {
        Err(reason) => {
            return Err(write_failure_text(&reason));
        }
        Ok(_) => {
            return Ok(());
        }
    }
}

/// Write the document BYTES once, atomically (decision 18: the one atomicity
/// owner, also for the PDF and ODS documents).
fn write_document_bytes(path: &Path, bytes: &[u8]) -> Result<(), String> {
    match fs_atomic::write_atomic_bytes(path, bytes) {
        Err(reason) => {
            return Err(write_failure_text(&reason));
        }
        Ok(_) => {
            return Ok(());
        }
    }
}

/// The text of one [`fs_atomic::WriteError`] — typed data and no `Display`, so
/// rendering it is the caller's job (the same treatment `import_work.rs` gives
/// the type).
fn write_failure_text(reason: &fs_atomic::WriteError) -> String {
    match reason {
        fs_atomic::WriteError::DirectoryRejected(dir, kind, message) => {
            return format!(
                "the directory [{}] was refused ({kind}): {message}",
                dir.to_string_lossy()
            );
        }
        fs_atomic::WriteError::PreviousUnreadable(target, kind, message) => {
            return format!(
                "the previous version of [{}] could not be read ({kind}): {message}",
                target.to_string_lossy()
            );
        }
        fs_atomic::WriteError::TempWriteFailed(target, kind, message) => {
            return format!(
                "the temporary file [{}] could not be written ({kind}): {message}",
                target.to_string_lossy()
            );
        }
        fs_atomic::WriteError::BackupWriteFailed(target, kind, message) => {
            return format!(
                "the backup [{}] could not be written ({kind}): {message}",
                target.to_string_lossy()
            );
        }
        fs_atomic::WriteError::RenameFailed(target, kind, message) => {
            return format!(
                "[{}] could not be renamed into place ({kind}): {message}",
                target.to_string_lossy()
            );
        }
    }
}

/// The message of a refusal of plan 3.3's writer (naming note: this is
/// [`writer::WriteError`], NOT the identically named type of `fs_atomic`; this
/// module touches both).
fn write_refusal_text(reason: writer::WriteError) -> String {
    match reason {
        writer::WriteError::CancelRequested => {
            return "the command stream was already asked to cancel".to_string();
        }
        writer::WriteError::AlreadyFinished(ended) => {
            return format!("the command stream already ended with {ended:?}");
        }
        writer::WriteError::Codec(codex) => {
            return proto::codec::error_text(&codex);
        }
        writer::WriteError::TotalPassed(promised) => {
            return format!("the stream promised {promised} items");
        }
    }
}

/// The text one [`transport_cfg::ConfigIssue`] of the analysis-plugin discovery
/// shows the interface (the rendering `import_work.rs` uses for the `plugins`
/// key, kept word-for-word identical here for the `analysis_plugins` key of
/// `data-files.md`: the two plugin keys of one file must not disagree about
/// what a complaint about them looks like).
fn config_issue_text(issue: &transport_cfg::ConfigIssue) -> String {
    match issue {
        transport_cfg::ConfigIssue::NotReadable(text) => {
            return format!("the configuration file could not be read: {text}");
        }
        transport_cfg::ConfigIssue::NotTOML(text) => {
            return format!("the configuration file is not TOML: {text}");
        }
        transport_cfg::ConfigIssue::WrongType(text) => {
            return format!("the configuration was refused: {text}");
        }
        transport_cfg::ConfigIssue::PortOutOfRange(value) => {
            return format!("the configured port {value} cannot be bound");
        }
        transport_cfg::ConfigIssue::PluginsNotStrings(text) => {
            return format!("the configured plugin list is malformed: {text}");
        }
        transport_cfg::ConfigIssue::PluginNotFound(text) => {
            return format!("the configured plugin [{text}] cannot be found in the data directory");
        }
        transport_cfg::ConfigIssue::PluginNotExecutable(text) => {
            return format!("the configured plugin [{text}] is not executable");
        }
        transport_cfg::ConfigIssue::ThresholdOutOfRange(value) => {
            return format!(
                "the classifier threshold {value} is refused: expected a value greater than 0 and lower than 1"
            );
        }
    }
}

/// One `log` event of the running command; a refusal of the stream (already
/// ended or cancelled) is immaterial to the interface, which is why it is not
/// swallowed as a store bug but left as the writer's own typed answer.
fn log_line(
    stream: &mut writer::CommandStream,
    sink: &mut dyn EventSink,
    level: String,
    text: String,
) {
    match writer::log(stream, sink, level, text) {
        Err(_) => {}
        Ok(_) => {}
    }
}

/// The whole text of `path`, and the complaint when it could NOT be read (the
/// shape `refine_work.rs`'s `read_store_text` gives the same case, told here as
/// a value because this module LOGS a complaint and keeps going rather than
/// ending the command): a file that is not there at all is the empty store with
/// NO complaint, the rule `technical::view::read_optional` applies to every
/// store file.
fn read_optional_text(path: &std::path::Path) -> (String, Option<String>) {
    match std::fs::read_to_string(path) {
        Err(reason) => {
            if reason.kind() == std::io::ErrorKind::NotFound {
                return (String::new(), None);
            }
            return (
                String::new(),
                Some(format!(
                    "[{}] could not be read: {reason}",
                    path.to_string_lossy()
                )),
            );
        }
        Ok(text) => {
            return (text, None);
        }
    }
}

/// The `tables` payload key: every table encoded the way the plugin protocol's
/// `table` event spells it, i.e. exactly the object the doc's
/// `core-event-result-analyze` example shows (`name`, `columns`,
/// `column_types`, `rows`) — the ONE codec of analysis tables the host and the
/// plugin protocol share.
fn tables_of(tables: &Vec<result::Table>) -> Value {
    let mut held = Vec::<Value>::new();
    for table in tables.iter() {
        held.push(analysis_host::json_of_table(table));
    }
    return Value::Array(held);
}

/// The `result` payload number: `serde_json`'s i64 without a cast.
fn number_of(value: i64) -> Value {
    return Value::Number(serde_json::Number::from(value));
}

// ============================================================================
// Tests
// ============================================================================

/// The trait the tests call [`AnalysisWork::do_command`] through.
#[cfg(test)]
use super::interpret::Work;

/// The SCRATCH PARENT of this module, MODULE-PRIVATE like every other store and
/// transport module's, so no test's cleanup can delete another module's scratch
/// tree.
#[cfg(test)]
const SCRATCH_PARENT: &str = "test-scratch-analysis-work";

/// The scratch ROOT of one test PROCESS: `test-scratch-analysis-work
/// /p<process id>`. The module-private parent alone is NOT collision-proof:
/// two concurrent `cargo test` runs of this workspace (GitHub issue #11)
/// share even the parent, so the per-process segment below it — the pattern
/// of `fs_atomic.rs` — is what keeps two runs from colliding on one test's
/// directory.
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
        "cannot create the analysis work test scratch directory after {SCRATCH_CREATE_ATTEMPTS} attempts: {}",
        dir.display()
    );
}

/// A scratch directory below this process's root, removed first if a failed
/// run left it behind and created anew.
#[cfg(test)]
fn scratch(name: String) -> std::path::PathBuf {
    let dir = scratch_root().join(name).to_path_buf();
    match std::fs::remove_dir_all(&dir) {
        Err(_) => {}
        Ok(_) => {}
    }
    create_scratch_dir(&dir);
    return dir;
}

/// Remove a scratch directory, then this process's segment and — best
/// effort, once the last test of this module is done — the empty parent.
#[cfg(test)]
fn scratch_release(dir: &std::path::PathBuf) {
    match std::fs::remove_dir_all(dir) {
        Err(_) => {}
        Ok(_) => {}
    }
    match std::fs::remove_dir(scratch_root()) {
        Err(_) => {}
        Ok(_) => {}
    }
    match std::fs::remove_dir(std::path::PathBuf::from(SCRATCH_PARENT)) {
        Err(_) => {}
        Ok(_) => {}
    }
}

/// Write `text` to `<store>/<rel>`, creating the directory of `rel` (the
/// `rules/` subdirectory, and `report/` nothing ever writes by hand) first.
#[cfg(test)]
fn write_file(store: &std::path::PathBuf, rel: &str, text: &str) {
    let path = store.join(rel);
    match path.parent() {
        None => {}
        Some(parent) => match std::fs::create_dir_all(parent) {
            Err(reason) => {
                panic!("cannot create an analysis-work fixture directory: {reason}");
            }
            Ok(_) => {}
        },
    }
    match std::fs::write(&path, text) {
        Err(reason) => {
            panic!("cannot write an analysis-work fixture: {reason}");
        }
        Ok(_) => {}
    }
}

/// The whole text of `path`, empty when it is not there (an unreadable path is
/// reported by the tests that care about it through `read_file` instead).
#[cfg(test)]
fn is_readable(path: &std::path::PathBuf) -> bool {
    match std::fs::metadata(path) {
        Err(_) => {
            return false;
        }
        Ok(_) => {
            return true;
        }
    }
}

/// The verbatim text of `testdata/transactions.csv` — the T2/T3/T4 fixture
/// store, copied verbatim the way those modules copy it (their `#[cfg(test)]`
/// consts are private to their modules).
#[cfg(test)]
const FIXTURE_TRANSACTIONS_TEXT: &str = r#"# Phin transactions -- append-only facts, never edited in place.
# columns: id;date;amount;currency;description;counterparty;source
# amount is an integer in minor units (cents); negative = expense.
# dates are normalised to YYYY-MM-DD; id = short content hash.
39945b2fed;2024-01-03;-3999;EUR;REWE MARKT 12;REWE MARKET;bank_a.pdf
f596357483;2024-01-09;-5990;EUR;DINNER ZUR LEITZ;ZUR LEITZ;bank_a.pdf
dc0db110c4;2024-01-15;42000;EUR;PAYMENT TO TOBIAS;TAXI BERLIN;bank_a.pdf
3d7478d7cc;2024-01-21;-1847;EUR;BOOKS ONLINE;THONIX;bank_a.pdf
2b5a9d2799;2024-01-24;-123456;EUR;MEGA MART 04;MEGA MART;bank_a.pdf
7a8051207a;2024-01-28;-12990;EUR;LIDL 0815;LIDL;bank_a.pdf
a86d11da9a;2024-02-03;-8990;EUR;ALDI 4711;ALDI;bank_b1.pdf
140ef279a4;2024-02-11;-2500;EUR;"TAXI AIRPORT; NIGHT";TAXI BERLIN;bank_b1.pdf
e86f3fc214;2024-02-17;85000;EUR;CLIENT PAYMENT;ALICE;bank_b1.pdf
fbd45cccf1;2024-02-24;-3456;EUR;REWE MARKT 12;REWE MARKET;bank_b1.pdf
58ed99aa4c;2024-03-02;-1590;EUR;CAFETARIA;CAFETARIA;bank_b2.pdf
80c63211a8;2024-03-05;-1500;EUR;REWE MARKT 12;REWE MARKET;bank_b2.pdf
80c63211a8#2;2024-03-05;-1500;EUR;REWE MARKT 12;REWE MARKET;bank_b2.pdf
5b35bef1fd;2024-03-19;-6789;EUR;AMAZON MARKETPLACE;AMZN;bank_b2.pdf
79caf386d4;2024-04-02;2599;EUR;LEGO STORE DE;LEGO STORE;mail_paypal.mbox
4fd4783f1e;2024-04-05;-1999;EUR;NETFLIX.COM;NETFLIX;mail_paypal.mbox
30fc834ea9;2024-04-09;899;EUR;BAKERY BERLIN;BAKERY BERLIN;mail_paypal.mbox
bad5886754;2024-04-12;-4500;EUR;STEAM PURCHASE;VALVE;mail_paypal.mbox
0cfe0127e0;2024-04-15;12000;EUR;CLIENT PAYMENT;ALICE;mail_paypal.mbox
3d3a5287f1;2024-04-18;-799;EUR;BOOKS ONLINE;THONIX;mail_paypal.mbox
06113c369c;2024-04-21;3450;EUR;"SUPERMARKET; DELICATES";DELICATES;mail_paypal.mbox
f9aeec83dc;2024-04-26;-2999;EUR;"TAXI AIRPORT; NIGHT";TAXI BERLIN;mail_paypal.mbox
"#;

/// The verbatim text of `testdata/rules/sample.rules` (as `rules/10-built-in.rules`):
/// every category it names is a node of the fixture tree, so the fixture store
/// runs analysis and report tests WITHOUT a "rules name categories the tree does
/// not" warning.
#[cfg(test)]
const FIXTURE_RULES_TEXT: &str = r#"# Phin sample rules -- one rule per line: pattern -> category
# '#' starts a comment, empty lines are ignored, file order = precedence.
# The exact pattern syntax is finalised in plan item 1.5; this sample
# shows literal, word-list and regex patterns.

REWE MARKT -> food:supermarket
ALDI -> food:supermarket
LIDL -> food:supermarket
ZUR LEITZ -> food:restaurant
CAFETARIA -> food:restaurant
TAXI -> finance:expense:transport
BOOKS ONLINE -> leisure:books
AMAZON MARKETPLACE -> leisure:games
regex:^PAYMENT TO -> finance:income
CLIENT PAYMENT -> finance:income
"#;

/// The verbatim text of `testdata/categories.csv`, the tree the fixture store's
/// rules name.
#[cfg(test)]
const FIXTURE_CATEGORIES_TEXT: &str = r#"# Phin categories -- tree of parent:child names, order is preserved.
# columns: parent;name
;food
;finance
;leisure
food;supermarket
food;restaurant
finance;income
finance;expense
expense;transport
expense;utilities
leisure;books
leisure;games
"#;

/// The T2/T3/T4 fixture store as a scratch data directory.
#[cfg(test)]
fn fixture_store(name: String) -> std::path::PathBuf {
    let store = scratch(name);
    write_file(&store, "transactions.csv", FIXTURE_TRANSACTIONS_TEXT);
    write_file(&store, "rules/10-built-in.rules", FIXTURE_RULES_TEXT);
    write_file(&store, "categories.csv", FIXTURE_CATEGORIES_TEXT);
    return store;
}

/// The frames one session wrote, collected instead of written to a stream —
/// read back with [`proto::codec::decode_line`] so no test compares bytes.
#[cfg(test)]
struct Frames {
    pub frames: Vec<String>,
}

#[cfg(test)]
fn collecting() -> Frames {
    return Frames {
        frames: Vec::<String>::new(),
    };
}

#[cfg(test)]
impl EventSink for Frames {
    fn write_line(&mut self, line: String) {
        self.frames.push(line.to_string());
    }
}

/// The typed events of the collected frames, every frame required to read back
/// as exactly one event of the protocol.
#[cfg(test)]
fn events_of(frames: &Vec<String>) -> Vec<proto::event::Event> {
    let mut events = Vec::<proto::event::Event>::new();
    for index in 0..frames.len() {
        match proto::codec::decode_line(&frames[index]) {
            Ok(proto::codec::Message::Outbound(event)) => {
                events.push(event);
            }
            _ => {
                panic!(
                    "the frame [{frame}] of the analysis work does not read back as one event of the protocol",
                    frame = frames[index].to_string()
                );
            }
        }
    }
    assert!(events.len() == frames.len());
    return events;
}

#[cfg(test)]
fn kinds_of(events: &Vec<proto::event::Event>) -> Vec<String> {
    let mut names = Vec::<String>::new();
    for index in 0..events.len() {
        names.push(proto::event::event_kind(&events[index]).to_string());
    }
    return names;
}

/// The `code` of every `error` event, as the text the interface reads.
#[cfg(test)]
fn codes_of(events: &Vec<proto::event::Event>) -> Vec<String> {
    let mut codes = Vec::<String>::new();
    for event in events.iter() {
        match event {
            proto::event::Event::Error(_, reason, _) => {
                codes.push(proto::event::reason_name(reason));
            }
            _ => {}
        }
    }
    return codes;
}

/// The `text` of every `error` and every `log` event, in order.
#[cfg(test)]
fn texts_of(events: &Vec<proto::event::Event>) -> Vec<String> {
    let mut texts = Vec::<String>::new();
    for event in events.iter() {
        match event {
            proto::event::Event::Error(_, _, text) => {
                texts.push(text.to_string());
            }
            proto::event::Event::Log(_, text) => {
                texts.push(text.to_string());
            }
            _ => {}
        }
    }
    return texts;
}

/// The payload of the one `result` event of a session.
#[cfg(test)]
fn payload_of(events: &Vec<proto::event::Event>) -> serde_json::Map<String, Value> {
    for event in events.iter() {
        match event {
            proto::event::Event::Result(_, payload) => {
                return payload.to_owned();
            }
            _ => {}
        }
    }
    panic!("the session wrote no result event");
}

/// The `done`/`total`/`file` triple of every `progress` event, as texts.
#[cfg(test)]
fn progress_of(events: &Vec<proto::event::Event>) -> Vec<(i64, i64, String)> {
    let mut found = Vec::<(i64, i64, String)>::new();
    for event in events.iter() {
        match event {
            proto::event::Event::Progress(_, done, total, file, _) => {
                let shown = match file {
                    None => String::new(),
                    Some(held) => held.to_string(),
                };
                found.push((*done, *total, shown));
            }
            _ => {}
        }
    }
    return found;
}

/// The `tables` array of an analyze payload.
#[cfg(test)]
fn tables_of_payload(payload: &serde_json::Map<String, Value>) -> Vec<Value> {
    match payload.get("tables") {
        Some(Value::Array(held)) => {
            return held.to_vec();
        }
        _ => {
            panic!("the analyze payload carries no tables array");
        }
    }
}

/// The string list of a table object (`columns`, `column_types`).
#[cfg(test)]
fn string_list(held: &Value) -> Vec<String> {
    match held {
        Value::Array(cells) => {
            let mut names = Vec::<String>::new();
            for cell in cells.iter() {
                match cell.as_str() {
                    None => {
                        panic!("a wire table list carries a cell that is not a string");
                    }
                    Some(one) => {
                        names.push(one.to_string());
                    }
                }
            }
            return names;
        }
        _ => {
            panic!("the wire table carries no array of strings");
        }
    }
}

/// The `name` of a wire table.
#[cfg(test)]
fn table_name(held: &Value) -> String {
    match held.get("name").and_then(Value::as_str) {
        None => {
            panic!("the wire table carries no name string");
        }
        Some(one) => {
            return one.to_string();
        }
    }
}

/// The wire rows of a wire table, each row rendered as one text so a test can
/// name a pinned row.
#[cfg(test)]
fn rows_of(held: &Value) -> Vec<String> {
    let rows = match held.get("rows") {
        Some(Value::Array(rows)) => rows.to_vec(),
        _ => {
            panic!("the wire table carries no rows array");
        }
    };
    let mut shown = Vec::<String>::new();
    for row in rows.iter() {
        match row {
            Value::Array(cells) => {
                let mut parts = Vec::<String>::new();
                for cell in cells.iter() {
                    parts.push(cell.to_string());
                }
                shown.push(format!("[{}]", parts.join(",")));
            }
            _ => {
                panic!("a wire row is not an array");
            }
        }
    }
    return shown;
}

/// The text a file holds, or a failing test's panic naming the path.
#[cfg(test)]
fn read_file(store: &std::path::PathBuf, rel: &str) -> String {
    let path = store.join(rel);
    match std::fs::read_to_string(&path) {
        Err(reason) => {
            panic!("[{}] was not readable: {reason}", path.to_string_lossy());
        }
        Ok(held) => {
            return held;
        }
    }
}

/// Locate `testdata/` relative to the test's working directory (the pattern
/// of `find_testdata_dir` in `core/src/technical/id.rs`: the package root
/// `core/` is the working directory, so the fixture directory sits one level
/// up).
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
                    "analysis-work tests cannot find testdata relative to the test's working directory"
                );
            }
            Some(parent) => {
                dir = parent.to_path_buf();
            }
        }
    }
}

#[test]
fn analyze_biggest_spendings_returns_the_pinned_table() {
    // The doc's own `core-command-analyze` line, through the seam: exactly one
    // `progress` (1 of 1) and ONE `result` whose payload names the analysis,
    // echoes the year, and carries the single biggest-spendings table of the
    // fixture store — the pinned columns, the pinned column types, and the
    // largest fixture expense as its first row (D-I: hand-computed from
    // `testdata/`, never read back from the code under test).
    let store = fixture_store("analyze_biggest_spendings".to_string());
    let mut work = AnalysisWork::new(store.to_path_buf());
    let mut out = collecting();
    let answered = work.do_command(
        Command::Analyze("biggest-spendings".to_string(), Some(2024)),
        &mut out,
    );
    assert!(answered == interpret::Answered::EndedWith);
    let events = events_of(&out.frames);
    assert!(kinds_of(&events) == ["progress".to_string(), "result".to_string()].to_vec());
    assert!(progress_of(&events) == vec![(1, 1, String::new())]);
    let payload = payload_of(&events);
    assert!(payload.get("name").and_then(Value::as_str) == Some("biggest-spendings"));
    assert!(payload.get("year").and_then(Value::as_i64) == Some(2024));
    let tables = tables_of_payload(&payload);
    assert!(tables.len() == 1);
    assert!(
        string_list(&tables[0]["columns"])
            == vec![
                "date".to_string(),
                "description".to_string(),
                "amount".to_string()
            ]
    );
    assert!(
        string_list(&tables[0]["column_types"])
            == vec!["date".to_string(), "text".to_string(), "money".to_string()]
    );
    assert!(rows_of(&tables[0])[0] == "[\"2024-01-24\",\"MEGA MART 04\",-123456]".to_string());
    scratch_release(&store);
}

#[test]
fn analyze_unknown_name_is_an_error_naming_the_builtins() {
    // Decision D-H, pinned through a WHOLE session: the unknown name answers
    // exactly one `error` event of the documented `unknown-command` code, whose
    // text names the name AND the four built-ins, and the loop carries on (the
    // `version` line after it is answered by the `hello` of the handshake, and
    // the `shutdown` ends the session clean).
    let store = fixture_store("analyze_unknown_name".to_string());
    let mut out = collecting();
    let mut input = interpret::scripted(
        vec![
            "{\"v\":1,\"cmd\":\"analyze\",\"name\":\"no-such\",\"year\":2024}\n".to_string(),
            "{\"v\":1,\"cmd\":\"version\",\"nonce\":\"0123456789ab\"}\n".to_string(),
            "{\"v\":1,\"cmd\":\"shutdown\"}\n".to_string(),
        ]
        .to_vec(),
    );
    let mut work = AnalysisWork::new(store.to_path_buf());
    let stopped = interpret::run(&mut input, &mut out, &mut work);
    assert!(stopped == interpret::Stop::ShutdownRequested);
    let events = events_of(&out.frames);
    assert!(kinds_of(&events) == ["error".to_string(), "hello".to_string()].to_vec());
    assert!(codes_of(&events) == ["unknown-command".to_string()].to_vec());
    assert!(texts_of(&events)[0] == "unknown analysis: no-such (built-ins: categories, cashflow, monthly-stats, biggest-spendings)".to_string());
    match &events[0] {
        proto::event::Event::Error(Some(name), _, _) => {
            assert!(name == "analyze");
        }
        _ => {
            assert!(
                false,
                "the error event of the unknown analysis names no command"
            );
        }
    }
    scratch_release(&store);
}

#[test]
fn analyze_cashflow_and_the_other_builtins_answer_tables() {
    // Every built-in slug answers exactly ONE table with the display name
    // decision 16 pins — `"<base name>< year>"` — and each run writes one
    // `progress` and one `result`.
    let store = fixture_store("analyze_the_builtins".to_string());
    let mut work = AnalysisWork::new(store.to_path_buf());
    let asked: Vec<(&str, &str)> = vec![
        ("categories", "income and expenses by category 2024"),
        ("cashflow", "cash flow 2024"),
        ("monthly-stats", "monthly statistics 2024"),
        ("biggest-spendings", "biggest spendings 2024"),
    ];
    for (slug, name) in asked.iter() {
        let mut out = collecting();
        let answered = work.do_command(Command::Analyze(slug.to_string(), Some(2024)), &mut out);
        assert!(answered == interpret::Answered::EndedWith);
        let events = events_of(&out.frames);
        assert!(kinds_of(&events) == ["progress".to_string(), "result".to_string()].to_vec());
        let payload = payload_of(&events);
        assert!(payload.get("name").and_then(Value::as_str) == Some(*slug));
        let tables = tables_of_payload(&payload);
        assert!(tables.len() == 1, "{slug}: {} tables", tables.len());
        assert!(table_name(&tables[0]) == name.to_string());
    }
    scratch_release(&store);
}

// --- the `list-analyses` verb (issue #14, decisions 7, 8 and 10) -----------

/// The fake analysis-plugin fixture directory of `core/tests/fixtures`, walked
/// up from the test's working directory the way `analysis_host`'s own fixture
/// finder does (the workspace `testdata` finder above is a different directory).
#[cfg(test)]
fn find_plugin_fixture_dir() -> std::path::PathBuf {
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
                    "analysis-work tests cannot find tests/fixtures relative to the test's working directory"
                );
            }
            Some(parent) => {
                dir = parent.to_path_buf();
            }
        }
    }
}

/// Write `text` to `<store>/<rel>` and give it the EXECUTABLE bit: an
/// `analysis_plugins` entry that is not runnable is refused outright (planning
/// decision 29), so the listing tests below need the bit.
#[cfg(test)]
#[cfg(unix)]
fn write_executable(store: &std::path::PathBuf, rel: &str, text: &str) {
    use std::os::unix::fs::PermissionsExt;
    write_file(store, rel, text);
    let path = store.join(rel);
    match std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)) {
        Err(reason) => {
            panic!(
                "cannot make the scratch analysis plugin [{}] executable: {reason}",
                path.to_string_lossy()
            );
        }
        Ok(_) => {}
    }
}

/// The text of a scratch plugin script answering the listing request with the
/// `names` array and the `end` terminator: enough for the dedupe test, which
/// needs declarations the shipped fixture does not hold (a built-in name, and
/// one plugin name declared by TWO plugins).
#[cfg(test)]
#[cfg(unix)]
fn declaring_plugin_text(names: &str) -> String {
    return r#"#!/bin/sh
echo '{"v":1,"event":"analyses","names":[__NAMES_]}'
echo '{"v":1,"event":"end"}'
"#
    .replace("__NAMES_", names);
}

/// The scratch plugin of the listing tests: an executable SHELL WRAPPER around
/// `fake_analysis.py <mode>`, below the data directory. `analysis_plugins` is an
/// array of executable PATHS (one argv element each), so a plugin taking an
/// argument is configured as a wrapper — the shape `data-files.md` spells.
#[cfg(test)]
#[cfg(unix)]
fn fake_plugin_wrapper(store: &std::path::PathBuf, rel: &str, mode: &str) {
    let fixture = find_plugin_fixture_dir()
        .join("fake_analysis.py")
        .to_string_lossy()
        .to_string();
    write_executable(
        store,
        rel,
        &format!("#!/bin/sh\nexec python3 {fixture} {mode}\n"),
    );
}

/// The `analyses` array of a `list-analyses` payload: every entry checked to
/// carry EXACTLY the two keys the doc example `core-event-result-list-analyses`
/// shows, and rendered as one `(name, source)` pair.
#[cfg(test)]
fn analyses_of_payload(payload: &serde_json::Map<String, Value>) -> Vec<(String, String)> {
    let rows = match payload.get("analyses") {
        Some(Value::Array(held)) => held.to_vec(),
        _ => {
            panic!("the list-analyses payload carries no analyses array: {payload:?}");
        }
    };
    let mut found = Vec::<(String, String)>::new();
    for row in rows.iter() {
        let held = match row {
            Value::Object(held) => held,
            _ => {
                panic!("an analyses entry is not an object: {row}");
            }
        };
        assert!(
            held.len() == 2 && held.contains_key("name") && held.contains_key("source"),
            "an analyses entry carries exactly the keys name and source: {row}"
        );
        let name = match held.get("name").and_then(Value::as_str) {
            None => {
                panic!("an analyses entry carries no name string: {row}");
            }
            Some(one) => one.to_string(),
        };
        let source = match held.get("source").and_then(Value::as_str) {
            None => {
                panic!("the analyses entry [{name}] carries no source string: {row}");
            }
            Some(one) => one.to_string(),
        };
        found.push((name, source));
    }
    return found;
}

/// The `level`/`text` pair of every `log` event, in the order written.
#[cfg(test)]
fn logs_of(events: &Vec<proto::event::Event>) -> Vec<(String, String)> {
    let mut found = Vec::<(String, String)>::new();
    for event in events.iter() {
        match event {
            proto::event::Event::Log(level, text) => {
                found.push((level.to_string(), text.to_string()));
            }
            _ => {}
        }
    }
    return found;
}

#[test]
fn list_analyses_lists_the_four_builtins_when_no_plugins_configured() {
    // Decision 7's built-in half, with NO `analysis_plugins` key in the store at
    // all: exactly one `result` (no `progress`, no `log` — a plugin-less run
    // complains of nothing), the four built-ins in `BUILTIN_ANALYSES` order, and
    // every one of them sourced `builtin`.
    let store = fixture_store("list_analyses_no_plugins".to_string());
    let mut work = AnalysisWork::new(store.to_path_buf());
    let mut out = collecting();
    let answered = work.do_command(Command::ListAnalyses, &mut out);
    assert!(answered == interpret::Answered::EndedWith);
    let events = events_of(&out.frames);
    assert!(kinds_of(&events) == ["result".to_string()].to_vec());
    let listed = analyses_of_payload(&payload_of(&events));
    assert_eq!(
        listed,
        vec![
            ("categories".to_string(), "builtin".to_string()),
            ("cashflow".to_string(), "builtin".to_string()),
            ("monthly-stats".to_string(), "builtin".to_string()),
            ("biggest-spendings".to_string(), "builtin".to_string()),
        ]
    );
    scratch_release(&store);
}

#[test]
#[cfg(unix)]
fn list_analyses_lists_plugin_declared_names() {
    // The plugin half of decision 7: the fake fixture that ANSWERS the listing
    // request declares `fake-alpha` and `fake-beta`, and they ride AFTER the
    // four built-ins, in the plugin's own declaration order, sourced `plugin`. A
    // clean listing logs nothing and writes no `progress`.
    let store = fixture_store("list_analyses_plugin_names".to_string());
    fake_plugin_wrapper(&store, "analysis-plugins/declares", "analyses-answer");
    write_file(
        &store,
        "phin.toml",
        "analysis_plugins = [\"./analysis-plugins/declares\"]\n",
    );
    let mut work = AnalysisWork::new(store.to_path_buf());
    let mut out = collecting();
    let answered = work.do_command(Command::ListAnalyses, &mut out);
    assert!(answered == interpret::Answered::EndedWith);
    let events = events_of(&out.frames);
    assert!(kinds_of(&events) == ["result".to_string()].to_vec());
    let listed = analyses_of_payload(&payload_of(&events));
    assert_eq!(
        listed,
        vec![
            ("categories".to_string(), "builtin".to_string()),
            ("cashflow".to_string(), "builtin".to_string()),
            ("monthly-stats".to_string(), "builtin".to_string()),
            ("biggest-spendings".to_string(), "builtin".to_string()),
            ("fake-alpha".to_string(), "plugin".to_string()),
            ("fake-beta".to_string(), "plugin".to_string()),
        ]
    );
    scratch_release(&store);
}

#[test]
#[cfg(unix)]
fn list_analyses_dedupes_plugin_name_that_collides_with_builtin() {
    // Decision 8 in BOTH pinned halves, through TWO plugins: the plugin naming a
    // built-in (`cashflow`) contributes nothing at all, and the plugin name the
    // two plugins declare rides exactly ONCE, the FIRST occurrence winning. The
    // four built-ins keep their places at the front either way.
    let store = fixture_store("list_analyses_dedupe".to_string());
    write_executable(
        &store,
        "analysis-plugins/declares_builtin_name",
        &declaring_plugin_text("\"cashflow\",\"shared-name\""),
    );
    write_executable(
        &store,
        "analysis-plugins/declares_again",
        &declaring_plugin_text("\"shared-name\",\"fake-gamma\""),
    );
    write_file(
        &store,
        "phin.toml",
        "analysis_plugins = [\"./analysis-plugins/declares_builtin_name\", \"./analysis-plugins/declares_again\"]\n",
    );
    let mut work = AnalysisWork::new(store.to_path_buf());
    let mut out = collecting();
    let answered = work.do_command(Command::ListAnalyses, &mut out);
    assert!(answered == interpret::Answered::EndedWith);
    let events = events_of(&out.frames);
    assert!(kinds_of(&events) == ["result".to_string()].to_vec());
    let listed = analyses_of_payload(&payload_of(&events));
    assert_eq!(
        listed,
        vec![
            ("categories".to_string(), "builtin".to_string()),
            ("cashflow".to_string(), "builtin".to_string()),
            ("monthly-stats".to_string(), "builtin".to_string()),
            ("biggest-spendings".to_string(), "builtin".to_string()),
            ("shared-name".to_string(), "plugin".to_string()),
            ("fake-gamma".to_string(), "plugin".to_string()),
        ]
    );
    scratch_release(&store);
}

#[test]
#[cfg(unix)]
fn list_analyses_warns_as_log_events_when_plugin_broken() {
    // A plugin that does not answer the listing request (the fake fixture's
    // `analyses-error` mode, the old-plugin shape the doc's Versioning rule
    // names) is ONE `log` warning naming it, and the command STILL answers its
    // one `result`: a broken plugin never costs the user the built-ins. The
    // `log` precedes the `result`, and the lister's own warning wears the
    // `analyses:` prefix.
    let store = fixture_store("list_analyses_broken_plugin".to_string());
    fake_plugin_wrapper(&store, "analysis-plugins/errors", "analyses-error");
    write_file(
        &store,
        "phin.toml",
        "analysis_plugins = [\"./analysis-plugins/errors\"]\n",
    );
    let mut work = AnalysisWork::new(store.to_path_buf());
    let mut out = collecting();
    let answered = work.do_command(Command::ListAnalyses, &mut out);
    assert!(answered == interpret::Answered::EndedWith);
    let events = events_of(&out.frames);
    assert!(kinds_of(&events) == ["log".to_string(), "result".to_string()].to_vec());
    let logged = logs_of(&events);
    assert!(logged.len() == 1, "exactly one warning: {logged:?}");
    assert!(
        logged[0].0 == "warning",
        "the listing warning is a warning-level log: {logged:?}"
    );
    assert!(
        logged[0].1.starts_with("analyses: "),
        "the listing warning carries the analyses prefix: {}",
        logged[0].1
    );
    assert!(
        logged[0].1.contains("./analysis-plugins/errors"),
        "the warning names the plugin: {}",
        logged[0].1
    );
    let listed = analyses_of_payload(&payload_of(&events));
    let builtins: Vec<(String, String)> = listed
        .iter()
        .filter(|(_name, source)| source == "builtin")
        .cloned()
        .collect();
    assert!(
        builtins.len() == 4,
        "the four built-ins still ride out: {listed:?}"
    );
    scratch_release(&store);
}

#[test]
#[cfg(unix)]
fn list_analyses_logs_a_malformed_plugin_key_and_still_succeeds() {
    // The malformed-key edge: a non-array `analysis_plugins` value is the typed
    // `ConfigIssue` of the config reader, logged as ONE `log` event carrying the
    // `config:` prefix, and NOTHING else changes — the plugin-less listing is
    // still the four built-ins plus the ONE terminal `result`.
    let store = fixture_store("list_analyses_malformed_key".to_string());
    write_file(&store, "phin.toml", "analysis_plugins = 3\n");
    let mut work = AnalysisWork::new(store.to_path_buf());
    let mut out = collecting();
    let answered = work.do_command(Command::ListAnalyses, &mut out);
    assert!(answered == interpret::Answered::EndedWith);
    let events = events_of(&out.frames);
    assert!(kinds_of(&events) == ["log".to_string(), "result".to_string()].to_vec());
    let logged = logs_of(&events);
    assert!(logged.len() == 1, "exactly one complaint: {logged:?}");
    assert!(
        logged[0].1.starts_with("config: "),
        "the config complaint carries the config prefix: {}",
        logged[0].1
    );
    let listed = analyses_of_payload(&payload_of(&events));
    assert!(
        listed.len() == 4 && listed.iter().all(|(_name, source)| source == "builtin"),
        "a malformed key costs NO built-in: {listed:?}"
    );
    scratch_release(&store);
}

// ---------------------------------------------------------------------------
// The `list-categories` and `list-unclassified` verbs
// ---------------------------------------------------------------------------

/// The `(parent, name)` pairs of one wire table, in the order the wire holds
/// them, read out of the JSON cells (the shape [`rows_of`] renders but never
/// folds, so a test that compares pairs is not fooled by its own rendering).
#[cfg(test)]
fn parent_name_pairs(held: &Value) -> Vec<(String, String)> {
    let rows = match held.get("rows") {
        Some(Value::Array(rows)) => rows.to_vec(),
        _ => {
            panic!("the wire table carries no rows array");
        }
    };
    let mut pairs = Vec::<(String, String)>::new();
    for row in rows.iter() {
        match row {
            Value::Array(cells) => {
                if cells.len() != 2 {
                    panic!("a categories row holds {} cells, not 2", cells.len());
                }
                let parent = match cells[0].as_str() {
                    None => {
                        panic!("a categories row carries a parent cell that is not text");
                    }
                    Some(one) => one.to_string(),
                };
                let name = match cells[1].as_str() {
                    None => {
                        panic!("a categories row carries a name cell that is not text");
                    }
                    Some(one) => one.to_string(),
                };
                pairs.push((parent.to_string(), name.to_string()));
            }
            _ => {
                panic!("a wire row is not an array");
            }
        }
    }
    return pairs;
}

/// The `(id, date, amount)` triple of every wire row of the `unclassified`
/// table, in the order the wire holds them (`rows_of` renders a row as text,
/// which cannot tell `"2024-01-24"` from any other date string positional).
#[cfg(test)]
fn unclassified_ids_dates_amounts(held: &Value) -> Vec<(String, String, i64)> {
    let rows = match held.get("rows") {
        Some(Value::Array(rows)) => rows.to_vec(),
        _ => {
            panic!("the wire table carries no rows array");
        }
    };
    let mut held_triples = Vec::<(String, String, i64)>::new();
    for row in rows.iter() {
        match row {
            Value::Array(cells) => {
                if cells.len() != 6 {
                    panic!("an unclassified row holds {} cells, not 6", cells.len());
                }
                let id = match cells[0].as_str() {
                    None => {
                        panic!("an unclassified row carries an id cell that is not text");
                    }
                    Some(one) => one.to_string(),
                };
                let date = match cells[1].as_str() {
                    None => {
                        panic!("an unclassified row carries a date cell that is not text");
                    }
                    Some(one) => one.to_string(),
                };
                let amount = match cells[2].as_i64() {
                    None => {
                        panic!("an unclassified row carries an amount cell that is not a number");
                    }
                    Some(number) => number,
                };
                held_triples.push((id.to_string(), date.to_string(), amount));
            }
            _ => {
                panic!("a wire row is not an array");
            }
        }
    }
    return held_triples;
}

#[test]
fn list_categories_lists_the_rows_of_the_file_in_file_order() {
    // D32's payload shape and the file-order rule of `data-files.md`: the one
    // table `categories`, columns `parent` and `name` both `text`, rows in the
    // order of the FILE — not in the order a derived tree visits its nodes.
    let store = fixture_store("list_categories_lists_the_file_rows".to_string());
    let mut work = AnalysisWork::new(store.to_path_buf());
    let mut out = collecting();
    let answered = work.do_command(Command::ListCategories, &mut out);
    assert!(answered == interpret::Answered::EndedWith);
    let events = events_of(&out.frames);
    // A payload-only command: ONE result and no progress line (the shape
    // `run_list_analyses` pins).
    assert!(kinds_of(&events) == ["result".to_string()].to_vec());
    let payload = payload_of(&events);
    let tables = tables_of_payload(&payload);
    assert!(tables.len() == 1);
    let table = &tables[0];
    assert!(table_name(table) == "categories".to_string());
    assert!(string_list(&table["columns"]) == ["parent".to_string(), "name".to_string()].to_vec());
    assert!(
        string_list(&table["column_types"]) == ["text".to_string(), "text".to_string()].to_vec()
    );
    // The rows of the fixture file, in the order the file writes them (the
    // header-only store of the comment lines excepted).
    let mut expected = Vec::<(String, String)>::new();
    for line in FIXTURE_CATEGORIES_TEXT.split("\n") {
        if line.len() == 0 || line.starts_with("#") {
            continue;
        }
        let mut parts = Vec::<String>::new();
        for part in line.split(';') {
            parts.push(part.to_string());
        }
        assert!(
            parts.len() == 2,
            "the fixture category row is not a pair: {line}"
        );
        expected.push((parts[0].to_string(), parts[1].to_string()));
    }
    assert!(expected.len() == 11);
    assert!(parent_name_pairs(table) == expected);
    scratch_release(&store);
}

#[test]
fn list_categories_of_a_store_without_categories_is_a_header_only_result() {
    // The empty-table edge case of the plan: a store with no `categories.csv`
    // answers its ONE result with the header and no rows — a `result`, never an
    // error — and creates nothing for it.
    let store = scratch("list_categories_without_categories".to_string());
    let mut work = AnalysisWork::new(store.to_path_buf());
    let mut out = collecting();
    let answered = work.do_command(Command::ListCategories, &mut out);
    assert!(answered == interpret::Answered::EndedWith);
    let events = events_of(&out.frames);
    assert!(kinds_of(&events) == ["result".to_string()].to_vec());
    let tables = tables_of_payload(&payload_of(&events));
    assert!(tables.len() == 1);
    assert!(table_name(&tables[0]) == "categories".to_string());
    assert!(rows_of(&tables[0]) == Vec::<String>::new());
    assert!(
        string_list(&tables[0]["columns"]) == ["parent".to_string(), "name".to_string()].to_vec()
    );
    scratch_release(&store);
}

#[test]
fn list_unclassified_lists_the_rows_the_rules_leave_unknown_in_date_id_order() {
    // NO classifier is configured in this fixture store (D17: absent ⇒ off), so
    // "after the model layer" here is the rules-and-overrides view — and the
    // table holds exactly those rows, sorted by date and then by `id`, under the
    // pinned columns and column types. (The model-classified case is T5's own
    // `read_view_with` test; this verb reads through that function, and the
    // integration test `core/tests/category_commands_lifecycle.rs` pins the
    // no-classifier end to end.)
    let store = fixture_store("list_unclassified_rules_only".to_string());
    let mut work = AnalysisWork::new(store.to_path_buf());
    let mut out = collecting();
    let answered = work.do_command(Command::ListUnclassified(None), &mut out);
    assert!(answered == interpret::Answered::EndedWith);
    let events = events_of(&out.frames);
    assert!(kinds_of(&events) == ["result".to_string()].to_vec());
    let tables = tables_of_payload(&payload_of(&events));
    assert!(tables.len() == 1);
    let table = &tables[0];
    assert!(table_name(table) == "unclassified".to_string());
    assert!(
        string_list(&table["columns"])
            == [
                "id".to_string(),
                "date".to_string(),
                "amount".to_string(),
                "currency".to_string(),
                "description".to_string(),
                "counterparty".to_string()
            ]
            .to_vec()
    );
    assert!(
        string_list(&table["column_types"])
            == [
                "text".to_string(),
                "date".to_string(),
                "money".to_string(),
                "text".to_string(),
                "text".to_string(),
                "text".to_string()
            ]
            .to_vec()
    );
    // The set the store's OWN rules-only view calls `unknown`, in the order the
    // table promises: date first, then id.
    let read = view::read_view(&store);
    let mut expected = Vec::<(String, String, i64)>::new();
    for entry in read.entries.iter() {
        if entry.category != Classification::Unknown {
            continue;
        }
        expected.push((
            entry.transaction.id.to_string(),
            entry.transaction.date.to_string(),
            entry.transaction.money.amount,
        ));
    }
    expected.sort_by(|left, right| -> std::cmp::Ordering {
        return (&left.1, &left.0).cmp(&(&right.1, &right.0));
    });
    assert!(
        expected.len() > 0,
        "the fixture store classifies every row of its own view"
    );
    assert!(unclassified_ids_dates_amounts(table) == expected);
    scratch_release(&store);
}

#[test]
fn list_unclassified_of_a_year_that_holds_none_is_a_header_only_result() {
    // The edge case of the plan: a `year` filter with no matching row is NOT an
    // error — one result, the header, no rows. Every fixture row is 2024, so the
    // year that holds them lists what no year lists.
    let store = fixture_store("list_unclassified_year_that_holds_none".to_string());
    let mut work = AnalysisWork::new(store.to_path_buf());
    let mut out = collecting();
    let answered = work.do_command(Command::ListUnclassified(Some(2001)), &mut out);
    assert!(answered == interpret::Answered::EndedWith);
    let events = events_of(&out.frames);
    assert!(kinds_of(&events) == ["result".to_string()].to_vec());
    let payload = payload_of(&events);
    let tables = tables_of_payload(&payload);
    assert!(table_name(&tables[0]) == "unclassified".to_string());
    assert!(rows_of(&tables[0]) == Vec::<String>::new());
    // The doc's result line echoes the `year` the command asked for, exactly as
    // `analyze` and `report` echo theirs.
    assert!(payload.get("year").and_then(Value::as_i64) == Some(2001));
    scratch_release(&store);

    let store = fixture_store("list_unclassified_year_2024".to_string());
    let mut work = AnalysisWork::new(store.to_path_buf());
    let mut out = collecting();
    let answered = work.do_command(Command::ListUnclassified(Some(2024)), &mut out);
    assert!(answered == interpret::Answered::EndedWith);
    let filtered = tables_of_payload(&payload_of(&events_of(&out.frames)));
    let store2 = fixture_store("list_unclassified_no_year".to_string());
    let mut other = AnalysisWork::new(store2.to_path_buf());
    let mut out2 = collecting();
    other.do_command(Command::ListUnclassified(None), &mut out2);
    let unfiltered_payload = payload_of(&events_of(&out2.frames));
    let unfiltered = tables_of_payload(&unfiltered_payload);
    // A listing with NO year asked for carries no `year` key, and the filtered
    // one carries the year it was given.
    assert!(unfiltered_payload.get("year").is_none());
    assert!(
        payload_of(&events_of(&out.frames))
            .get("year")
            .and_then(Value::as_i64)
            == Some(2024)
    );
    assert!(
        unclassified_ids_dates_amounts(&filtered[0])
            == unclassified_ids_dates_amounts(&unfiltered[0])
    );
    assert!(unclassified_ids_dates_amounts(&filtered[0]).len() > 0);
    scratch_release(&store);
    scratch_release(&store2);
}

#[test]
fn report_markdown_writes_the_expected_file_and_payload() {
    // D-B in both halves: the payload names `report/2024.md` and the file that
    // lands THERE is the rendered DOCUMENT — the title heading plus the four
    // built-in tables in decision 16's order, each under a level-2 heading of
    // its own display name. Exactly one progress event carries the file.
    let store = fixture_store("report_markdown_writes_the_file".to_string());
    let mut work = AnalysisWork::new(store.to_path_buf());
    let mut out = collecting();
    let answered = work.do_command(
        Command::Report("markdown".to_string(), Some(2024)),
        &mut out,
    );
    assert!(answered == interpret::Answered::EndedWith);
    let events = events_of(&out.frames);
    let payload = payload_of(&events);
    assert!(payload.get("format").and_then(Value::as_str) == Some("markdown"));
    assert!(payload.get("year").and_then(Value::as_i64) == Some(2024));
    assert!(payload.get("path").and_then(Value::as_str) == Some("report/2024.md"));
    let written = read_file(&store, "report/2024.md");
    assert!(written.starts_with("# Phin report 2024\n"));
    for heading in [
        "## income and expenses by category 2024",
        "## cash flow 2024",
        "## monthly statistics 2024",
        "## biggest spendings 2024",
    ]
    .iter()
    {
        assert!(
            written.contains(heading),
            "the document holds no heading [{heading}]: {written}"
        );
    }
    let progress = progress_of(&events);
    assert!(
        progress.len() == 5,
        "one progress per table plus the write: {progress:?}"
    );
    assert!(progress[0] == (1, 5, String::new()));
    assert!(progress[4] == (5, 5, "report/2024.md".to_string()));
    scratch_release(&store);
}

#[test]
fn report_without_a_year_is_the_all_document() {
    // Decision 17, the no-year half: the payload carries NO `year` key at all,
    // the path is `report/all.html`, and the bytes are a complete HTML document
    // (plan 5.7 leans on the doctype for LibreOffice).
    let store = fixture_store("report_without_a_year".to_string());
    let mut work = AnalysisWork::new(store.to_path_buf());
    let mut out = collecting();
    let answered = work.do_command(Command::Report("html".to_string(), None), &mut out);
    assert!(answered == interpret::Answered::EndedWith);
    let events = events_of(&out.frames);
    let payload = payload_of(&events);
    assert!(payload.get("year").is_none());
    assert!(payload.get("path").and_then(Value::as_str) == Some("report/all.html"));
    assert!(read_file(&store, "report/all.html").starts_with("<!DOCTYPE html>"));
    scratch_release(&store);
}

#[test]
fn report_twice_overwrites_and_keeps_the_previous_version() {
    // D-B's "rewritten in place (atomic temporary file + rename, previous
    // version kept as `<path>.bak`)": the second run replaces the document and
    // keeps the first one as its backup.
    let store = fixture_store("report_twice_overwrites".to_string());
    let mut work = AnalysisWork::new(store.to_path_buf());
    for _run in 0..2 {
        let mut out = collecting();
        let answered = work.do_command(
            Command::Report("markdown".to_string(), Some(2024)),
            &mut out,
        );
        assert!(answered == interpret::Answered::EndedWith);
        let events = events_of(&out.frames);
        assert!(kinds_of(&events).last() == Some(&"result".to_string()));
    }
    let backup = store.join("report").join("2024.md.bak");
    match std::fs::metadata(&backup) {
        Err(reason) => {
            panic!("[{}] is missing: {reason}", backup.to_string_lossy());
        }
        Ok(held) => {
            assert!(
                held.len() > 0,
                "the backup of the previous document is empty"
            );
        }
    }
    assert!(read_file(&store, "report/2024.md").contains("# Phin report 2024"));
    scratch_release(&store);
}

#[test]
fn report_unknown_format_is_an_error_and_writes_nothing() {
    // Decision D-H's other half, and D-B's path rule pinned as a DECISION and
    // not as a cleanup: `report_path` answers `None` for a format none of the
    // four names, that answer goes out on the interpreter's `AnswerWith` route
    // (which is why the session below, and not the bare seam call, is what pins
    // the `error` event), and NOTHING of the `report/` directory is created.
    let store = fixture_store("report_unknown_format".to_string());
    assert!(report_path("xyz", Some(2024)).is_none());
    let mut out = collecting();
    let mut input = interpret::scripted(
        vec![
            "{\"v\":1,\"cmd\":\"report\",\"format\":\"xyz\",\"year\":2024}\n".to_string(),
            "{\"v\":1,\"cmd\":\"shutdown\"}\n".to_string(),
        ]
        .to_vec(),
    );
    let mut work = AnalysisWork::new(store.to_path_buf());
    let stopped = interpret::run(&mut input, &mut out, &mut work);
    assert!(stopped == interpret::Stop::ShutdownRequested);
    let events = events_of(&out.frames);
    assert!(kinds_of(&events) == ["error".to_string()].to_vec());
    assert!(codes_of(&events) == ["unknown-command".to_string()].to_vec());
    assert!(
        texts_of(&events)[0] == "unknown report format: xyz (markdown, html, pdf, ods)".to_string()
    );
    assert!(!is_readable(&store.join("report")));
    scratch_release(&store);
}

#[test]
fn report_pdf_uses_the_converter_or_reports_converter_missing() {
    // The machine this phase runs on: `pandoc` is NOT installed and LibreOffice
    // is, so the second half of this test is the NORMAL path of D-E (LibreOffice
    // from the rendered HTML). The first half pins the same command on a machine
    // with NEITHER converter, through the documented `program_overrides` seam:
    // the warning names both programs, the code is `converter-missing`, and no
    // file and no export workspace is left behind.
    let store = fixture_store("report_pdf_missing_converter".to_string());
    let bogus_office = "phin-test-bogus-office-program".to_string();
    let bogus_pandoc = "phin-test-bogus-pandoc-program".to_string();
    let mut work = AnalysisWork::new(store.to_path_buf());
    work.program_overrides = Some((bogus_office.to_string(), bogus_pandoc.to_string()));
    let mut out = collecting();
    let mut input = interpret::scripted(
        vec![
            "{\"v\":1,\"cmd\":\"report\",\"format\":\"pdf\",\"year\":2024}\n".to_string(),
            "{\"v\":1,\"cmd\":\"shutdown\"}\n".to_string(),
        ]
        .to_vec(),
    );
    let stopped = interpret::run(&mut input, &mut out, &mut work);
    assert!(stopped == interpret::Stop::ShutdownRequested);
    let events = events_of(&out.frames);
    assert!(codes_of(&events) == ["converter-missing".to_string()].to_vec());
    // Four `progress` (one per rendered table of the report) plus the ONE log
    // warning and the ONE terminal `error`: the stream of a report whose
    // converter is missing never reaches its write, so it reports fewer items
    // than it promised, which the doc allows.
    let names = kinds_of(&events);
    let mut expected = Vec::<String>::new();
    for _ in 0..4 {
        expected.push("progress".to_string());
    }
    expected.push("log".to_string());
    expected.push("error".to_string());
    assert!(
        names == expected,
        "the events of the missing-converter pdf leg are {names:?}"
    );
    let warning = texts_of(&events)[0].to_string();
    assert!(
        warning.contains("pandoc") && warning.contains("libreoffice"),
        "the warning names neither converter: {warning}"
    );
    let report_dir = store.join("report");
    // Neither the workspace of decision 19 nor any part of a conversion is left
    // behind: the refused pdf wrote NOTHING.
    match std::fs::read_dir(&report_dir) {
        Err(_) => {}
        Ok(entries) => {
            for held in entries {
                let shown = match held {
                    Err(_) => "<unreadable entry>".to_string(),
                    Ok(one) => one.file_name().to_string_lossy().to_string(),
                };
                panic!("the refused pdf left [{shown}] in report/ behind");
            }
        }
    }
    assert!(!is_readable(&report_dir.join("2024.pdf")));
    scratch_release(&store);

    // And the exercised fallback of D-E on THIS machine: LibreOffice reads the
    // rendered HTML, and the bytes that land in the data directory really are a
    // PDF. The LibreOffice start-up this leg pays for is seconds, and no
    // assertion of this test depends on how long any part of it takes.
    let store = fixture_store("report_pdf_through_libreoffice".to_string());
    let mut work = AnalysisWork::new(store.to_path_buf());
    let mut out = collecting();
    let answered = work.do_command(Command::Report("pdf".to_string(), Some(2024)), &mut out);
    if answered != interpret::Answered::EndedWith {
        let events = events_of(&out.frames);
        scratch_release(&store);
        panic!(
            "the pdf report of this machine did not end with its result: {:?} {:?}",
            kinds_of(&events),
            texts_of(&events)
        );
    }
    let events = events_of(&out.frames);
    assert!(kinds_of(&events).last() == Some(&"result".to_string()));
    let payload = payload_of(&events);
    assert!(payload.get("path").and_then(Value::as_str) == Some("report/2024.pdf"));
    let bytes = match std::fs::read(store.join("report").join("2024.pdf")) {
        Err(reason) => {
            panic!("the pdf report wrote no file: {reason}");
        }
        Ok(held) => held,
    };
    assert!(
        bytes.starts_with(b"%PDF-"),
        "the file behind report/2024.pdf is no PDF: {} bytes",
        bytes.len()
    );
    // The export workspace of decision 19 went with the command: `report/` holds
    // the document and nothing else.
    let mut names = Vec::<String>::new();
    match std::fs::read_dir(&store.join("report")) {
        Err(_) => {}
        Ok(entries) => {
            for held in entries {
                match held {
                    Err(_) => {}
                    Ok(one) => {
                        names.push(one.file_name().to_string_lossy().to_string());
                    }
                }
            }
        }
    }
    assert!(
        names == vec!["2024.pdf".to_string()],
        "report/ holds more than the document: {names:?}"
    );
    scratch_release(&store);
}

#[test]
fn report_cancelled_before_the_write_leaves_no_file() {
    // "Cancellation" at the only place a whole-command daemon makes it visible
    // (amendment A6): the pre-cancelled stream answers the ONE `cancelled` event,
    // writes NO result, and the document never reaches the data directory —
    // nothing half-written, nothing written at all.
    let store = fixture_store("report_cancelled_before_write".to_string());
    let work = AnalysisWork::new(store.to_path_buf());
    let mut out = collecting();
    // The no-classifier fixture keeps `build_report` progress-free; the tree
    // and scoring phases of issue #21 ride this sink (D8-A pins them for the
    // classifier case in the stub-encoder tests below).
    let document = work.build_report(Some(2024), "report", &mut out);
    let mut stream = writer::start("report".to_string(), 0);
    let mut tables_phase = writer::stream_phase("report");
    writer::request_cancel(&mut stream);
    let answered = work.run_report(
        &mut stream,
        &mut tables_phase,
        &mut out,
        &document,
        "markdown",
        Some(2024),
        "report/2024.md",
    );
    assert!(answered == interpret::Answered::EndedWith);
    let events = events_of(&out.frames);
    assert!(kinds_of(&events) == ["cancelled".to_string()].to_vec());
    match &events[0] {
        proto::event::Event::Cancelled(Some(name)) => {
            assert!(name == "report");
        }
        _ => {
            assert!(false, "the cancelled event names no command");
        }
    }
    match std::fs::metadata(&store.join("report").join("2024.md")) {
        Ok(_) => {
            panic!("the cancelled report wrote a file");
        }
        Err(_) => {}
    }
    scratch_release(&store);
}

#[test]
fn every_other_verb_still_comes_from_import_work() {
    // Decision 21's chain, through the wrapper: `import` is answered by the
    // UNTOUCHED `ImportWork` (its payload keys are `added`/`annotations`/`linked`
    // — a refusal by `WiredNowhere` would be an `error` naming plan item 4.8),
    // and `core/tests/import_lifecycle.rs` stays green with the daemon now
    // running `AnalysisWork`.
    let store = scratch("every_other_verb_from_import_work".to_string());
    let fixtures = find_testdata_dir();
    let mailbox = fixtures.join("mail_paypal.mbox");
    if !mailbox.is_file() {
        panic!(
            "the fixture mailbox [{}] is not a file",
            mailbox.to_string_lossy()
        );
    }
    let mut work = AnalysisWork::new(store.to_path_buf());
    let mut out = collecting();
    let answered = work.do_command(
        Command::Import(mailbox.to_string_lossy().to_string()),
        &mut out,
    );
    assert!(answered == interpret::Answered::EndedWith);
    let events = events_of(&out.frames);
    assert!(codes_of(&events).len() == 0);
    assert!(kinds_of(&events).last() == Some(&"result".to_string()));
    let payload = payload_of(&events);
    for key in [
        "added".to_string(),
        "annotations".to_string(),
        "linked".to_string(),
    ]
    .iter()
    {
        assert!(
            payload.get(key).is_some(),
            "the import result of the chain carries no {key} key"
        );
    }
    assert!(
        payload
            .get("annotations")
            .and_then(Value::as_i64)
            .unwrap_or(0)
            > 0
    );
    scratch_release(&store);
}

#[test]
fn the_documented_report_example_payload_shape_holds() {
    // The doc example `core-event-result-report`
    // (`{"v":1,"event":"result","cmd":"report","format":"html","year":2024,
    // "path":"report/2024.html"}`) is the whole payload: `format`, `year`,
    // `path` — and the `path` VALUE of that example is the value
    // [`report_path`] computes (the doc string tested here, not a proto helper
    // that is `#[cfg(test)]`-private to `proto`, decision 36).
    let store = fixture_store("the_documented_report_payload".to_string());
    let mut work = AnalysisWork::new(store.to_path_buf());
    let mut out = collecting();
    let answered = work.do_command(Command::Report("html".to_string(), Some(2024)), &mut out);
    assert!(answered == interpret::Answered::EndedWith);
    let payload = payload_of(&events_of(&out.frames));
    let mut keys = Vec::<String>::new();
    for (key, _value) in payload.iter() {
        keys.push(key.to_string());
    }
    assert!(keys == vec!["format".to_string(), "path".to_string(), "year".to_string()]);
    assert!(payload.get("path").and_then(Value::as_str) == Some("report/2024.html"));
    assert!(
        report_path("html", Some(2024))
            == Some(("report/2024.html".to_string(), "html".to_string()))
    );
    scratch_release(&store);
}

#[test]
fn the_overflow_marker_row_survives_the_wire_and_refuses_the_sum() {
    // Decision 34's end-to-end contract, the signal plan 5.8 hands the user: an
    // analysis whose money fold exceeded `i64` replaced that row's money cells
    // with the pinned `overflow` marker (the row enters through the table's
    // public `rows` field, past `add_row`), the wire payload carries those
    // marker cells as TEXT — no number is dropped or wrapped — and
    // [`result::money_sum`] refuses the marked column with `NotMoney`, which is
    // the warning a caller logs. The store here is a scratch store holding two
    // income rows that only overflow together: i64::MAX and 1.
    let store = scratch("the_overflow_marker_row".to_string());
    write_file(
        &store,
        "transactions.csv",
        "# columns: id;date;amount;currency;description;counterparty;source\naaaa1111aaaa;2024-01-05;9223372036854775807;EUR;MEGA MART 04;MEGA MART;fixture\naaaa2222aaaa;2024-01-06;1;EUR;MEGA MART 04;MEGA MART;fixture\n",
    );
    write_file(
        &store,
        "rules/10-built-in.rules",
        "MEGA MART -> food:supermarket\n",
    );
    write_file(&store, "categories.csv", FIXTURE_CATEGORIES_TEXT);
    // 1. Through the protocol: the marker row reaches the interface as text.
    let mut work = AnalysisWork::new(store.to_path_buf());
    let mut out = collecting();
    let answered = work.do_command(
        Command::Analyze("categories".to_string(), Some(2024)),
        &mut out,
    );
    assert!(answered == interpret::Answered::EndedWith);
    let events = events_of(&out.frames);
    let payload = payload_of(&events);
    let tables = tables_of_payload(&payload);
    assert!(tables.len() == 1);
    assert!(
        string_list(&tables[0]["columns"])
            == vec![
                "category".to_string(),
                "income".to_string(),
                "expense".to_string(),
                "net".to_string()
            ]
    );
    assert!(
        string_list(&tables[0]["column_types"])
            == vec![
                "text".to_string(),
                "money".to_string(),
                "money".to_string(),
                "money".to_string()
            ]
    );
    // Both rows of that category subtree — the `food` roll-up AND the
    // `food:supermarket` row itself — carry the marker, because the roll-up
    // inherits the overflow of its child (no number is dropped or wrapped).
    let mut expected_rows = Vec::<String>::new();
    expected_rows.push("[\"food\",\"overflow\",\"overflow\",\"overflow\"]".to_string());
    expected_rows.push("[\"food:supermarket\",\"overflow\",\"overflow\",\"overflow\"]".to_string());
    assert!(rows_of(&tables[0]) == expected_rows);
    // 2. The same table as the analysis produced it: its money column refuses to
    // be summed, typed, at the pinned column index. The marker cells are text,
    // so `NotMoney(column, Kind::Text)` is the loss signal — never a wrapped,
    // truncated or silently skipped number.
    let view = view::read_view(&store);
    let (tree, complaints) = analyse_categories::category_tree_at(&store);
    assert!(complaints.is_empty());
    let table = analyse_categories::income_expense_by_category(&view.entries, &tree, Some(2024));
    let income_column = match result::column_of(&table, "income") {
        None => {
            panic!(
                "the categories table holds no income column: {:?}",
                result::header(&table)
            );
        }
        Some(held) => held,
    };
    assert!(income_column == 1);
    assert!(
        result::money_sum(&table, income_column)
            == Err(result::SumError::NotMoney(1, result::Kind::Text))
    );
    scratch_release(&store);
}

#[test]
fn the_wrong_type_refusal_text_is_pinned_in_full() {
    // What the event stream shows for one `transport_cfg::ConfigIssue::WrongType`
    // is this renderer's sentence PLUS the complaint the variant carries, so the
    // whole text is pinned here. `WrongType` carries more than a wrong JSON
    // type — a refused RANGE, refused CONTENT inside a TEXT key, and the NAME of
    // a SECTION — so the sentence may name nothing but the refusal itself; a
    // sentence claiming a type lies about three of the four. This is one of the
    // FOUR renderers that must agree word-for-word. The `range` and `content`
    // texts below are verbatim out of the producers of `transport_cfg`; the bare
    // `root` text is NOT: no producer emits a bare file name, and it is kept
    // exactly to pin the renderer over a name with nothing around it (the
    // variant accepts any string). Mutating this renderer's sentence fails this
    // test.
    let range = "core.idle_timeout must be a POSITIVE number of seconds, saw -5".to_string();
    let content = "core.address has an empty host".to_string();
    let root = "phin.toml".to_string();
    let shown_range = config_issue_text(&transport_cfg::ConfigIssue::WrongType(range));
    let shown_content = config_issue_text(&transport_cfg::ConfigIssue::WrongType(content));
    let shown_root = config_issue_text(&transport_cfg::ConfigIssue::WrongType(root));
    assert!(
        shown_range
            == "the configuration was refused: core.idle_timeout must be a POSITIVE number of seconds, saw -5",
        "the refusal text names what was refused, never a kind of defect: {shown_range}"
    );
    assert!(
        shown_content == "the configuration was refused: core.address has an empty host",
        "the refusal text names what was refused, never a kind of defect: {shown_content}"
    );
    assert!(
        shown_root == "the configuration was refused: phin.toml",
        "the refusal text names what was refused, never a kind of defect: {shown_root}"
    );
}

#[test]
fn the_not_readable_refusal_text_is_pinned_in_full() {
    // The sentence below is what the `log` event of an analysis run shows for one
    // `transport_cfg::ConfigIssue::NotReadable`, so the WHOLE text is pinned
    // here. `NotReadable` carries the OS's OWN message for a configuration file
    // that EXISTS but cannot be READ (that variant's doc); the text below is the
    // SHAPE of that message (`read_to_string` of a `phin.toml` that is a
    // DIRECTORY answers `Is a directory`), not a literal any producer contains.
    // Mutating this renderer's `NotReadable` sentence fails this test.
    let shown = config_issue_text(&transport_cfg::ConfigIssue::NotReadable(
        "Is a directory (os error 21)".to_string(),
    ));
    assert!(
        shown == "the configuration file could not be read: Is a directory (os error 21)",
        "the reading sentence names the FILE and carries the OS's own message: {shown}"
    );
}

#[test]
fn the_not_toml_refusal_text_is_pinned_in_full() {
    // One `transport_cfg::ConfigIssue::NotTOML` carries `basic_toml`'s OWN
    // message, which names its line and column in the PARSER'S OWN, 1-based
    // wording and carries NO second location (that variant's doc: the producers
    // append nothing). The text below is VERBATIM out of the producer for a
    // `phin.toml` reading `bareword`; the PRODUCER's own text is pinned in
    // `transport_cfg::the_not_toml_text_carries_the_parser_message_alone`, and
    // what THIS test pins is the renderer's sentence: mutating it fails here.
    let shown = config_issue_text(&transport_cfg::ConfigIssue::NotTOML(
        "expected an equals, found a newline at line 1 column 9".to_string(),
    ));
    assert!(
        shown
            == "the configuration file is not TOML: expected an equals, found a newline at line 1 column 9",
        "the parse sentence names the FORMAT and carries the parser's own message: {shown}"
    );
}

#[test]
fn the_port_out_of_range_refusal_text_is_pinned_in_full() {
    // `transport_cfg::ConfigIssue::PortOutOfRange` carries THE PORT ITSELF (an
    // `i64`, not a complaint text) and exists exactly because this rendering must
    // not be bypassed by a `WrongType` mapping. BOTH refused edges of the range
    // rule (`int_of`: below ZERO, above 65_535) are pinned, since the value is
    // the whole payload and the sentence must show it. Mutating this renderer's
    // port sentence fails this test.
    let shown_high = config_issue_text(&transport_cfg::ConfigIssue::PortOutOfRange(70_000));
    let shown_low = config_issue_text(&transport_cfg::ConfigIssue::PortOutOfRange(-1));
    assert!(
        shown_high == "the configured port 70000 cannot be bound",
        "the port sentence carries the PORT, not a key name: {shown_high}"
    );
    assert!(
        shown_low == "the configured port -1 cannot be bound",
        "the port sentence carries the PORT, not a key name: {shown_low}"
    );
}

#[test]
fn the_plugins_not_strings_refusal_text_is_pinned_in_full() {
    // One `transport_cfg::ConfigIssue::PluginsNotStrings` names WHICH plugin key
    // is at fault and WHICH shape rule it broke — BOTH plugin keys of
    // `data-files.md` ("Configuration (TOML)") and BOTH shape refusals (not an
    // ARRAY at all, an ENTRY that is not a STRING) ride in this one variant, and
    // the carried texts below are verbatim out of the producers of
    // `transport_cfg` (the `analysis_plugins` key is the one THIS command reads).
    // Mutating this renderer's plugin-list sentence fails this test.
    let shown_shape = config_issue_text(&transport_cfg::ConfigIssue::PluginsNotStrings(
        "analysis_plugins is not an array of executable path strings".to_string(),
    ));
    let shown_entry = config_issue_text(&transport_cfg::ConfigIssue::PluginsNotStrings(
        "analysis_plugins entry 0 is not a string".to_string(),
    ));
    assert!(
        shown_shape
            == "the configured plugin list is malformed: analysis_plugins is not an array of executable path strings",
        "the plugin-list sentence names the LIST and carries the shape complaint: {shown_shape}"
    );
    assert!(
        shown_entry
            == "the configured plugin list is malformed: analysis_plugins entry 0 is not a string",
        "the plugin-list sentence names the LIST and carries the shape complaint: {shown_entry}"
    );
}

#[test]
fn the_plugin_not_found_refusal_text_is_pinned_in_full() {
    // One `transport_cfg::ConfigIssue::PluginNotFound` carries the CONFIGURED
    // path exactly as `data-files.md` spelled it (`plugin_program_issue`: the
    // resolved path cannot be METADATA'd, or exists but is not a FILE). The
    // sentence puts that path in BRACKETS, so the brackets are part of the
    // user-facing text and are pinned with it. Mutating this renderer's
    // missing-plugin sentence fails this test.
    let shown = config_issue_text(&transport_cfg::ConfigIssue::PluginNotFound(
        "./analysers/bank-x".to_string(),
    ));
    assert!(
        shown == "the configured plugin [./analysers/bank-x] cannot be found in the data directory",
        "the missing-plugin sentence names the CONFIGURED path as configured: {shown}"
    );
}

#[test]
fn the_plugin_not_executable_refusal_text_is_pinned_in_full() {
    // One `transport_cfg::ConfigIssue::PluginNotExecutable` carries the
    // CONFIGURED path of a file that EXISTS but whose mode carries no bit of
    // `0o111` (upstream issue #2, planning decision 29). Distinct from
    // `PluginNotFound` above: the file is THERE, it cannot be RUN, and the
    // sentence says so. Mutating this renderer's unrunnable-plugin sentence fails
    // this test.
    let shown = config_issue_text(&transport_cfg::ConfigIssue::PluginNotExecutable(
        "./analysers/unrunnable".to_string(),
    ));
    assert!(
        shown == "the configured plugin [./analysers/unrunnable] is not executable",
        "the unrunnable sentence names the CONFIGURED path and refuses only EXECUTION: {shown}"
    );
}

// ---------------------------------------------------------------------------
// Tests: the classifier keys of `phin.toml` and T11's lazy fetch (D17/D18/
// D30, amendment C7). A configured model whose CACHE is NOT there is the
// warn-and-continue case: the FIRST classifier-using command fetches (never
// start-up, never construction), the fetcher is the injected seam so no test
// touches a network, and the genuine complaint — the typed complaints of a
// malformed key and the ensure or load refusal, NEVER progress content, that
// issue #21 (D3-A) streams LIVE as log and progress events — is logged AT
// MOST ONCE per session, not once per analyze.
// ---------------------------------------------------------------------------

/// The `log` texts of the collected events that are classifier complaints
/// (T11: the load refusal AND the download refusal both start their sentence
/// with `classifier model`). Issue #21 (D3-A) narrowed this to the WARN-level
/// complaint: the download's progress content streams LIVE as `info` lines
/// and byte events now, so only a genuine problem — level `warning` — counts.
#[cfg(test)]
fn classifier_warning_count(events: &Vec<proto::event::Event>) -> usize {
    let mut found = 0;
    for event in events.iter() {
        match event {
            proto::event::Event::Log(level, text) => {
                if level.as_str() == "warning" && text.contains("classifier model") {
                    found += 1;
                }
            }
            _ => {}
        }
    }
    return found;
}

/// The ONE `warning`-level log text of the collected events — the warn-ONCE
/// complaint itself, isolated from the LIVE `info` lines issue #21 emits
/// around it.
#[cfg(test)]
fn warn_log_text(events: &Vec<proto::event::Event>) -> String {
    for event in events.iter() {
        match event {
            proto::event::Event::Log(level, text) => {
                if level.as_str() == "warning" {
                    return text.to_string();
                }
            }
            _ => {}
        }
    }
    panic!("the session wrote no warn-level log event");
}

/// The seam type of the T11 first-use fetch test: the fetcher only,
/// `Send + Sync` so the `Arc` seam fits the field's type — the SAME shape
/// [`model_store::ensure_model_with`] takes (issue #21: `Content-Length`
/// promised, then reader).
#[cfg(test)]
type FetchSeam =
    dyn Fn(&str) -> Result<(Option<u64>, Box<dyn std::io::Read + Send>), String> + Send + Sync;

#[test]
fn classifier_model_download_failure_warns_once_per_session() {
    // The DEFAULT model id is configured — and T11 moved the fetch to the
    // FIRST classifier use: the fetcher is the injected seam (no network in
    // the workspace gate), a FAILING fake fetch is the ONE warning of the
    // whole session, and the session classifies rules-only afterwards.
    let store = fixture_store("classifier_model_download_failure_warns_once".to_string());
    write_file(
        &store,
        "phin.toml",
        "[classifier]\nmodel = \"sentence-transformers/paraphrase-multilingual-MiniLM-L12-v2\"\n",
    );
    let mut work = AnalysisWork::new(store.to_path_buf());
    let asked: std::sync::Arc<std::sync::Mutex<Vec<String>>> =
        std::sync::Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
    let asked_for_seam = asked.to_owned();
    let seam: std::sync::Arc<FetchSeam> = std::sync::Arc::new(move |url: &str| {
        match asked_for_seam.lock() {
            Err(poisoned) => poisoned.into_inner().push(url.to_string()),
            Ok(mut guard) => guard.push(url.to_string()),
        }
        return Err("the test fetcher refuses every url".to_string());
    });
    work.classifier_fetch_test = Some(seam);
    // The CONSTRUCTION of the work — the start of an interface session, the
    // place T4 once fetched — fetches NOTHING (T11's core pin).
    {
        let guard = match asked.lock() {
            Err(poisoned) => poisoned.into_inner(),
            Ok(guard) => guard,
        };
        assert!(guard.is_empty(), "construction never fetches: {guard:?}");
    }
    let mut first = collecting();
    assert!(
        work.do_command(Command::Analyze("categories".to_string(), None), &mut first)
            == interpret::Answered::EndedWith
    );
    let mut second = collecting();
    assert!(
        work.do_command(
            Command::Analyze("categories".to_string(), None),
            &mut second
        ) == interpret::Answered::EndedWith
    );
    let first_events = events_of(&first.frames);
    let second_events = events_of(&second.frames);
    // ONCE over the two runs — and the FIRST run is the one that earned it.
    assert!(classifier_warning_count(&first_events) == 1);
    assert!(classifier_warning_count(&second_events) == 0);
    // The ONE warn line names the store's OWN complaint (the seam's text)
    // and NOTHING of progress content: issue #21 (D3-A) dropped the joined
    // progress warn, the download reports LIVE.
    let warning = warn_log_text(&first_events);
    assert!(
        warning.contains("classifier model download failed")
            && warning.contains("the test fetcher refuses every url"),
        "the warn line carries the fetcher's complaint: {warning}"
    );
    assert!(
        !warning.contains("downloading classifier model file"),
        "the warn line carries NO joined progress content: {warning}"
    );
    // The fetch's MILESTONE line is a live `info` log event now — the
    // download IS visible without any joined warn.
    let milestone_live = first_events.iter().any(|event| match event {
        proto::event::Event::Log(level, text) => {
            level.as_str() == "info" && text.contains("downloading classifier model file")
        }
        _ => false,
    });
    assert!(
        milestone_live,
        "the milestone line streams live: {first_events:?}"
    );
    // A REFUSED fetch promised no bytes, so no byte events — and the shape
    // of the first run is the live milestone log, the warn, the tables
    // phase, the result.
    assert!(
        kinds_of(&first_events)
            == [
                "log".to_string(),
                "log".to_string(),
                "progress".to_string(),
                "result".to_string()
            ]
            .to_vec(),
        "live milestone log before the one warn: {:?}",
        kinds_of(&first_events)
    );
    assert!(kinds_of(&second_events) == ["progress".to_string(), "result".to_string()].to_vec());
    // The ONE slot init fetched exactly once — the session never refetches.
    let guard = match asked.lock() {
        Err(poisoned) => poisoned.into_inner(),
        Ok(guard) => guard,
    };
    assert!(guard.len() == 1, "exactly one fetch attempt: {guard:?}");
    scratch_release(&store);
}

#[test]
fn the_model_fetch_is_the_first_classifier_uses_act_not_the_sessions_start() {
    // T11's pin, both halves: construction (the start of an interface
    // session) fetches NOTHING, and the first classifier-using analysis
    // DOES call the fetcher — then still answers its table (rules-only, the
    // seam's bytes are not the pinned ones, so the ensure refuses and the
    // session never loads a model), with the one warn line naming the
    // checksum complaint. The second analysis fetches nothing a second time.
    let store = fixture_store("model_fetch_at_first_classifier_use".to_string());
    write_file(
        &store,
        "phin.toml",
        "[classifier]\nmodel = \"sentence-transformers/paraphrase-multilingual-MiniLM-L12-v2\"\n",
    );
    let mut work = AnalysisWork::new(store.to_path_buf());
    let asked: std::sync::Arc<std::sync::Mutex<Vec<String>>> =
        std::sync::Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
    let asked_for_seam = asked.to_owned();
    // A fetcher that HANDS BYTES (not the pinned ones — the digest check then
    // refuses, no network either way) and RECORDS every url it was asked.
    let seam: std::sync::Arc<FetchSeam> = std::sync::Arc::new(move |url: &str| {
        match asked_for_seam.lock() {
            Err(poisoned) => poisoned.into_inner().push(url.to_string()),
            Ok(mut guard) => guard.push(url.to_string()),
        }
        let bytes = b"not-the-pinned-bytes".to_vec();
        let length = bytes.len() as u64;
        return Ok((Some(length), Box::new(std::io::Cursor::new(bytes))));
    });
    work.classifier_fetch_test = Some(seam);
    {
        let guard = match asked.lock() {
            Err(poisoned) => poisoned.into_inner(),
            Ok(guard) => guard,
        };
        assert!(guard.is_empty(), "construction never fetches: {guard:?}");
    }
    let mut out = collecting();
    assert!(
        work.do_command(Command::Analyze("categories".to_string(), None), &mut out)
            == interpret::Answered::EndedWith
    );
    let events = events_of(&out.frames);
    // The FIRST classifier-using command fetched: the urls are recorded.
    let guard = match asked.lock() {
        Err(poisoned) => poisoned.into_inner(),
        Ok(guard) => guard,
    };
    assert!(guard.len() >= 1, "the first analysis fetched: {guard:?}");
    let first_fetch_count = guard.len();
    // And the fetch ran through the model STORE: the refusal text is the
    // store's own checksum complaint, once, inside the one warn line —
    // WITHOUT any joined progress content (issue #21, D3-A): the byte
    // counters of the promised `Content-Length` streamed as `progress`
    // events BEFORE the result, and the milestone line streamed as a live
    // `info` log.
    assert!(classifier_warning_count(&events) == 1);
    let warning = warn_log_text(&events);
    assert!(
        warning.contains("failed its sha256 check") && !warning.contains("downloading classifier"),
        "the ensure kept its verification, progress content is gone: {warning}"
    );
    let byte_progress = events.iter().any(|event| match event {
        proto::event::Event::Progress(cmd, done, total, file, unit) => {
            cmd == "analyze"
                && *total > 0
                && *done <= *total
                && file.as_deref() == Some("config.json")
                && unit.as_deref() == Some("bytes")
        }
        _ => false,
    });
    assert!(
        byte_progress,
        "the download streamed byte progress events: {events:?}"
    );
    // The analysis answered anyway — rules-only, table and result intact;
    // the first event is the LIVE milestone log, then the byte progress,
    // then the one warn, the tables phase and the result.
    assert!(
        kinds_of(&events)
            == [
                "log".to_string(),
                "progress".to_string(),
                "log".to_string(),
                "progress".to_string(),
                "result".to_string()
            ]
            .to_vec(),
        "live download events before the result: {:?}",
        kinds_of(&events)
    );
    let payload = payload_of(&events);
    assert!(tables_of_payload(&payload).len() == 1);
    // The second analysis takes the slot: NEVER a second fetch, never a
    // second warn line.
    drop(guard);
    let mut out2 = collecting();
    assert!(
        work.do_command(Command::Analyze("categories".to_string(), None), &mut out2)
            == interpret::Answered::EndedWith
    );
    let guard = match asked.lock() {
        Err(poisoned) => poisoned.into_inner(),
        Ok(guard) => guard,
    };
    assert!(
        guard.len() == first_fetch_count,
        "the first analysis fetched once and never again"
    );
    let second_events = events_of(&out2.frames);
    assert!(classifier_warning_count(&second_events) == 0);
    assert!(kinds_of(&second_events) == ["progress".to_string(), "result".to_string()].to_vec());
    scratch_release(&store);
}

// ---------------------------------------------------------------------------
// Tests: the LIVE phases of issue #21 — the tree-node encode, the per-text
// scoring and the tables all stream `progress` while the command WORKS, not
// after it. The stub ENCODER seam (D10-B's visibility, no model file, no
// network) loads a real session classifier whose every score sits under the
// 0.4 gate, so the store's `Unknown` set stays the rules-only set the
// fixtures pin while all three phases still stream.
// ---------------------------------------------------------------------------

/// The recording stub ENCODER of the phase tests (the shape of the
/// `classifier_encoder_test` seam): every text embeds as the SAME single
/// zero vector — every score is `0.0`, under every threshold — and every
/// ask and batch is RECORDED, which is how a test says the tree encode and
/// the scoring batch happened exactly once per session.
#[cfg(test)]
struct PhaseStubEncoder {
    asked: std::sync::Mutex<Vec<String>>,
    batches: std::sync::Mutex<Vec<Vec<String>>>,
}

#[cfg(test)]
impl PhaseStubEncoder {
    fn new() -> PhaseStubEncoder {
        return PhaseStubEncoder {
            asked: std::sync::Mutex::new(Vec::<String>::new()),
            batches: std::sync::Mutex::new(Vec::<Vec<String>>::new()),
        };
    }

    fn batch_sizes(&self) -> Vec<usize> {
        let guard = match self.batches.lock() {
            Err(poisoned) => poisoned.into_inner(),
            Ok(guard) => guard,
        };
        return guard.iter().map(|one| one.len()).collect();
    }
}

#[cfg(test)]
impl category_classifier::EncoderLike for PhaseStubEncoder {
    fn encode_text(&self, text: &str) -> Result<Vec<f32>, String> {
        match self.asked.lock() {
            Err(poisoned) => poisoned.into_inner().push(text.to_string()),
            Ok(mut guard) => guard.push(text.to_string()),
        }
        return Ok(vec![0.0f32; 1]);
    }

    fn encode_batch(&self, texts: &[&str]) -> Result<Vec<Vec<f32>>, String> {
        let chunk: Vec<String> = texts.iter().map(|one| one.to_string()).collect();
        match self.batches.lock() {
            Err(poisoned) => poisoned.into_inner().push(chunk),
            Ok(mut guard) => guard.push(chunk),
        };
        return texts
            .iter()
            .map(|one| self.encode_text(one))
            .collect::<Result<Vec<Vec<f32>>, String>>();
    }
}

/// The `phin.toml` that TURNS the model on: the DEFAULT registry id, the one
/// `model_registry::lookup` lists (the fetch rides the encoder seam's skip,
/// no network either way).
#[cfg(test)]
const PHIN_MODEL_TOML: &str =
    "[classifier]\nmodel = \"sentence-transformers/paraphrase-multilingual-MiniLM-L12-v2\"\n";

/// The store's OWN still-`Unknown` rows (the rules-only view): the scoring
/// phase must report exactly that many events, and the model under the gate
/// changes nothing of the set.
#[cfg(test)]
fn unknown_rows(store: &std::path::PathBuf) -> usize {
    let mut unknown = 0;
    for entry in view::read_view(store).entries.iter() {
        if entry.category == Classification::Unknown {
            unknown = unknown + 1;
        }
    }
    assert!(unknown > 0, "the fixture store classifies every row");
    return unknown;
}

#[test]
fn analyze_with_a_stub_model_streams_tree_then_scoring_then_tables() {
    // Issue #21's WHOLE point, `analyze` half (D1-A, D8-A, D10-B, D13-A):
    // the FIRST analyze of the session emits the tree phase (1..=11 of 11 —
    // the eleven nodes of the fixture `categories.csv`, before the FIRST
    // scored text), the scoring phase (1..=N of N, N the store's `Unknown`
    // rows), and the tables phase (1..=1 of 1) — ALL strictly before the
    // one `result`. The WARM session (second analyze, same `AnalysisWork`)
    // emits NO tree line at all (the OnceLock slot re-runs neither the load
    // nor the tree phase) and the FULL scoring phase again — cache hits
    // resolve immediately and still report per text.
    let store = fixture_store("analyze_stub_model_streams_phases".to_string());
    write_file(&store, "phin.toml", PHIN_MODEL_TOML);
    let encoder = std::sync::Arc::new(PhaseStubEncoder::new());
    let mut work = AnalysisWork::new(store.to_path_buf());
    work.classifier_encoder_test = Some(encoder.to_owned());
    let unknowns = unknown_rows(&store) as i64;
    let mut out = collecting();
    assert!(
        work.do_command(Command::Analyze("categories".to_string(), None), &mut out)
            == interpret::Answered::EndedWith
    );
    let events = events_of(&out.frames);
    let kinds = kinds_of(&events);
    // 11 tree + N scoring + 1 table progress lines, then the one result.
    let progress = progress_of(&events);
    let mut expected_kinds = vec!["progress".to_string(); 11 + unknowns as usize + 1];
    expected_kinds.push("result".to_string());
    assert!(kinds == expected_kinds, "the analyze phases are {kinds:?}");
    let tree_expected: Vec<(i64, i64, String)> =
        (1..=11).map(|one| (one, 11, String::new())).collect();
    let scoring_expected: Vec<(i64, i64, String)> = (1..=unknowns)
        .map(|one| (one, unknowns, String::new()))
        .collect();
    let tables_expected = vec![(1, 1, String::new())];
    let mut expected = tree_expected.to_vec();
    expected.extend(scoring_expected.to_vec());
    expected.extend(tables_expected.to_vec());
    assert!(
        progress == expected,
        "tree (1..=11,11) THEN scoring (1..=N,N) THEN tables (1..=1,1): {progress:?}"
    );
    // The encoder saw ONE batch of N scoring texts, and NOTHING else, for
    // the whole session so far (the tree encode is 11 one-text asks).
    assert!(
        encoder.batch_sizes() == vec![unknowns as usize],
        "one scoring batch for the first analyze: {:?}",
        encoder.batch_sizes()
    );
    // The WARM session: no tree line, full scoring, one table, one result.
    let mut out2 = collecting();
    assert!(
        work.do_command(
            Command::Analyze("biggest-spendings".to_string(), None),
            &mut out2
        ) == interpret::Answered::EndedWith
    );
    let warm_events = events_of(&out2.frames);
    let warm_progress = progress_of(&warm_events);
    let mut warm_expected = scoring_expected.to_vec();
    warm_expected.extend(tables_expected.to_vec());
    assert!(
        warm_progress == warm_expected,
        "the warm session streams NO tree line and the full scoring again: {warm_progress:?}"
    );
    assert!(
        kinds_of(&warm_events).last() == Some(&"result".to_string()),
        "the warm analyze still ends with its result"
    );
    assert!(
        encoder.batch_sizes() == vec![unknowns as usize],
        "the warm analyze re-dots the CACHE, it does not re-encode: {:?}",
        encoder.batch_sizes()
    );
    scratch_release(&store);
}

#[test]
fn list_unclassified_with_a_stub_model_streams_scoring_before_its_result() {
    // D8-A's `list-unclassified` half: a verb that streamed NOTHING before
    // now streams the tree phase (11 of 11) and the scoring phase (N of N)
    // before the one `result` — and the RESULT PAYLOAD stays the rules-only
    // table (the stub scores under the gate, the set is unchanged).
    let store = fixture_store("list_unclassified_stub_model_phases".to_string());
    write_file(&store, "phin.toml", PHIN_MODEL_TOML);
    let encoder = std::sync::Arc::new(PhaseStubEncoder::new());
    let mut work = AnalysisWork::new(store.to_path_buf());
    work.classifier_encoder_test = Some(encoder.to_owned());
    let unknowns = unknown_rows(&store) as i64;
    let mut out = collecting();
    assert!(
        work.do_command(Command::ListUnclassified(None), &mut out)
            == interpret::Answered::EndedWith
    );
    let events = events_of(&out.frames);
    let kinds = kinds_of(&events);
    let mut expected_kinds = vec!["progress".to_string(); 11 + unknowns as usize];
    expected_kinds.push("result".to_string());
    assert!(kinds == expected_kinds, "the list phases are {kinds:?}");
    let progress = progress_of(&events);
    let tree_expected: Vec<(i64, i64, String)> =
        (1..=11).map(|one| (one, 11, String::new())).collect();
    let scoring_expected: Vec<(i64, i64, String)> = (1..=unknowns)
        .map(|one| (one, unknowns, String::new()))
        .collect();
    let mut expected = tree_expected.to_vec();
    expected.extend(scoring_expected.to_vec());
    assert!(
        progress == expected,
        "tree THEN scoring, both before the result: {progress:?}"
    );
    // The result payload: the doc's `unclassified` table, the same rows the
    // rules-only view calls unknown (the stub scores `0.0` under the gate).
    let tables = tables_of_payload(&payload_of(&events));
    assert!(table_name(&tables[0]) == "unclassified".to_string());
    assert!(unclassified_ids_dates_amounts(&tables[0]).len() == unknowns as usize);
    scratch_release(&store);
}

#[test]
fn report_with_a_stub_model_streams_tree_scoring_and_tables_phases() {
    // D8-A's `report` half: tree (1..=11,11), scoring (1..=N,N), and the
    // tables-AND-write phase (1..=5,5, the last one naming the written
    // file) — all before the one `result`, whose payload is UNCHANGED.
    let store = fixture_store("report_stub_model_phases".to_string());
    write_file(&store, "phin.toml", PHIN_MODEL_TOML);
    let encoder = std::sync::Arc::new(PhaseStubEncoder::new());
    let mut work = AnalysisWork::new(store.to_path_buf());
    work.classifier_encoder_test = Some(encoder.to_owned());
    let unknowns = unknown_rows(&store) as i64;
    let mut out = collecting();
    assert!(
        work.do_command(
            Command::Report("markdown".to_string(), Some(2024)),
            &mut out
        ) == interpret::Answered::EndedWith
    );
    let events = events_of(&out.frames);
    let kinds = kinds_of(&events);
    let mut expected_kinds = vec!["progress".to_string(); 11 + unknowns as usize + 5];
    expected_kinds.push("result".to_string());
    assert!(kinds == expected_kinds, "the report phases are {kinds:?}");
    let progress = progress_of(&events);
    let tree_expected: Vec<(i64, i64, String)> =
        (1..=11).map(|one| (one, 11, String::new())).collect();
    let scoring_expected: Vec<(i64, i64, String)> = (1..=unknowns)
        .map(|one| (one, unknowns, String::new()))
        .collect();
    let mut tables_expected: Vec<(i64, i64, String)> =
        (1..=5).map(|one| (one, 5, String::new())).collect();
    tables_expected[4] = (5, 5, "report/2024.md".to_string());
    let mut expected = tree_expected.to_vec();
    expected.extend(scoring_expected.to_vec());
    expected.extend(tables_expected.to_vec());
    assert!(
        progress == expected,
        "tree THEN scoring THEN tables-and-write, all before the result: {progress:?}"
    );
    let payload = payload_of(&events);
    assert!(payload.get("format").and_then(Value::as_str) == Some("markdown"));
    assert!(payload.get("year").and_then(Value::as_i64) == Some(2024));
    assert!(payload.get("path").and_then(Value::as_str) == Some("report/2024.md"));
    assert!(read_file(&store, "report/2024.md").starts_with("# Phin report 2024\n"));
    scratch_release(&store);
}

/// The SCORER SEAM of the cache-warning test (brief test (g), the analysis
/// half): a scorer that scores nothing, batched or not, and a sidecar that
/// REFUSES the atomic write — the very text [`super::category_classifier`]
/// hands the caller when `fs_atomic` refuses the rename.
#[cfg(test)]
struct RefusingCacheScorer {}

#[cfg(test)]
impl category_classifier::CategoryScorer for RefusingCacheScorer {
    fn score(&self, _text: &str) -> Option<(String, f64)> {
        return None;
    }

    fn persist_cache(&self) -> Result<(), String> {
        return Err("the sidecar path is a directory in this test".to_string());
    }
}

/// The scorer whose sidecar is CLEAN — either nothing to persist (the trait
/// DEFAULT) or a write that works. Neither earns a warning.
#[cfg(test)]
struct QuietCacheScorer {}

#[cfg(test)]
impl category_classifier::CategoryScorer for QuietCacheScorer {
    fn score(&self, _text: &str) -> Option<(String, f64)> {
        return None;
    }
}

#[test]
fn a_sidecar_that_refuses_the_write_rides_the_run_warnings() {
    // Issue #20, decision 10's warn path: EVERY classifier-using read ends
    // with the sidecar rewrite, and the rewrite's failure is ONE warning
    // beside the classifier's other warnings — the same `log` line the
    // stream already renders, never a new event type, never a refused
    // command. The helper of the three read sites is what this pins (the
    // REAL write of a REAL model is the ignored route of the classifier
    // module; the workspace gate loads no model).
    let store = fixture_store("sidecar_refusal_rides_the_warnings".to_string());
    let work = AnalysisWork::new(store.to_path_buf());
    // A `None` scorer — D17's no-model session — persists nothing and owes
    // not one warning.
    let mut warnings = Vec::<String>::new();
    work.persist_classifier_cache(None, &mut warnings);
    assert!(warnings.is_empty(), "no model, no cache, no warning");
    // The refusal becomes the pinned text.
    let refusing = RefusingCacheScorer {};
    work.persist_classifier_cache(Some(&refusing), &mut warnings);
    assert!(
        warnings.len() == 1,
        "the refusal is exactly one warning: {warnings:?}"
    );
    let text = match warnings.first() {
        None => {
            panic!("the refusal is a warning");
        }
        Some(held) => held.to_string(),
    };
    assert!(
        text.starts_with("classifier embedding cache not saved: ")
            && text.contains("the sidecar path is a directory in this test"),
        "the warning names the cache and carries the store's own complaint: [{text}]"
    );
    // A clean persist — the trait DEFAULT of a scorer that caches nothing —
    // adds nothing to the run.
    let quiet = QuietCacheScorer {};
    let mut clean = Vec::<String>::new();
    work.persist_classifier_cache(Some(&quiet), &mut clean);
    assert!(
        clean.is_empty(),
        "a scorer that caches nothing warns nothing"
    );
    scratch_release(&store);
}
