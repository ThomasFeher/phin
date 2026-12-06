//! The pending-link confirmation pair of plan item 6.3 — `list-pending` and
//! `confirm-annotation` wired into the interpreter (requirement R002,
//! `doc/architecture/architecture.md`, "Mail as annotation (R002)": "An
//! annotation is linked automatically to a transaction when date, amount and
//! counterparty fit; the link carries a confidence value. Low confidence
//! links are kept as *pending* and are listed by the UI so the user can
//! confirm or reject them.").
//!
//! [`interpret::WiredNowhere`] refused both verbs with the `io` code naming
//! this plan item; this module is what it deferred, and it is NOT touched (D7
//! pins the refusal table of the fallback as the contract it is).
//! [`AnnotationWork`] is the [`interpret::Work`] the chain of decision D5 puts
//! between the refine work and the analysis work (see `core/src/main.rs`):
//! `RefineWork → AnnotationWork → AnalysisWork → ImportWork →
//! interpret::WiredNowhere`, exactly the layer-per-item pattern the refine
//! work established, so EVERY other verb of the two layers below stays
//! untouched and this module arms ONLY `list-pending` and
//! `confirm-annotation`.
//!
//! What the two commands do, fixed for the doc pair of this task
//! (`doc/architecture/core-protocol.md`, the `core-command-confirm-annotation`
//! / `core-event-result-confirm` and `core-command-list-pending` /
//! `core-event-result-pending` pairs):
//!
//! * `list-pending` reads `annotations.csv`, folds it by the append-only
//!   last-wins rule of `data-files.md` ("Append-only rule"), see
//!   [`store_sidefiles::last_wins_annotations`], and lists every surviving
//!   row whose `ref` is EMPTY and whose confidence is exactly [`link::CONF_PENDING`] (decision
//!   D8 — the ONLY pending form the store keeps, because the candidate ids a
//!   `LinkStatus::Pending` carries are NOT persisted, only a `log` event line
//!   of the import that wrote them), sorted by annotation id;
//! * `confirm-annotation(annotation, id)` REPLACES the annotation through
//!   [`store_sidefiles::replace_annotation`] with the same id, the target's
//!   `ref` and [`link::CONF_LINKED`] — the superseded row stays in the file
//!   and the LAST entry for the id wins — while `confirm-annotation
//!   (annotation, reject)` keeps the annotation stored but ORPHAN it (D8):
//!   an EMPTY `ref` and [`link::CONF_ORPHAN`], which also takes it off the
//!   pending list;
//! * relinking an ALREADY-linked annotation is legal (the architecture names
//!   no rule against re-linking, and the last-wins mechanism handles it), and
//!   a re-confirmation identical to the row on file changes no byte yet still
//!   answers `result` — the append-only store never rewrites a line.
//!
//! The annotation id survives relinking by construction: the id hash of
//! `mail_annotate` excludes `ref` and `confidence`, so the replacement row
//! carries the SAME id the extraction computed (the task's R002 "the link
//! carries a confidence value" — what changes is never the annotation).
//!
//! The two refusals of decision D6 are the ONE `error` event whose code is
//! `unknown-annotation` (the `annotation` names no stored annotation id) and
//! — for the `id` target — the SAME `unknown-transaction` code plan item 6.2
//! documents and reuses here (the `id` names no stored transaction); every
//! one of them leaves every data file untouched, checked BEFORE any write.

use std::path::Path;
use std::path::PathBuf;

use proto::command::Command;
use proto::command::ConfirmTarget;
use proto::command::command_name;
use proto::event::ErrorReason;
use serde_json::Map;
use serde_json::Value;

use super::analysis_work::AnalysisWork;
use super::interpret;
use super::writer;
use super::writer::EventSink;
use crate::domain::annotation::Annotation;
use crate::technical::fs_atomic;
use crate::technical::id;
use crate::technical::link;
use crate::technical::store_sidefiles;
use crate::technical::store_transactions;

/// The store file of `doc/architecture/data-files.md` holding the annotations
/// (columns `id;ref;text;items;source;confidence`). `import_work.rs` holds its
/// own copy of this name and this module owns its own — there is NO shared
/// store-path constant, matching the pattern of `OVERRIDES_FILE` in
/// `refine_work.rs`.
const ANNOTATIONS_FILE: &str = "annotations.csv";

/// The store file holding the transactions a confirmation targets.
const TRANSACTIONS_FILE: &str = "transactions.csv";

/// The `level` of the `log` events of these commands: a corrupt store line is
/// too important for `info` and too soft for a hard failure (the same level
/// `refine_work.rs` and `import_work.rs` use).
const LEVEL_WARN: &str = "warn";

/// The `total` a confirmation promises its stream: one replacement, one item.
/// NO `progress` event is written — the whole command is one atomic decision
/// (the same shape `refine_work.rs` drives).
const ITEMS_OF_A_CONFIRMATION: i64 = 1;

/// The work behind the `list-pending` and `confirm-annotation` verbs of the
/// command table, plus the whole rest of the command table (`set-category`
/// above it, `analyze`/`report`/`import` below it, everything else through
/// [`interpret::WiredNowhere`]).
///
/// The data directory it is handed is the anchor every store file is opened
/// through — the SAME `--data-dir=` the daemon threads through
/// `core/src/main.rs` and `technical::transport`.
pub struct AnnotationWork {
    /// The data directory of this daemon instance: the store `list-pending`
    /// reads (`annotations.csv`) and the pair `confirm-annotation` reads and
    /// writes (`annotations.csv`, `transactions.csv`).
    data_dir: PathBuf,
    /// Every verb but the confirmation pair (decision D5: the wrapper keeps
    /// the existing chain intact and changes one line at each injection
    /// site — the refine work above it falls through to this type).
    fallback: AnalysisWork,
}

impl AnnotationWork {
    /// The annotation work reading from and writing to the data directory
    /// `data_dir`; every other verb goes to the `AnalysisWork` `fallback`.
    pub fn new(data_dir: PathBuf, fallback: AnalysisWork) -> AnnotationWork {
        return AnnotationWork {
            data_dir: data_dir,
            fallback: fallback,
        };
    }
}

/// The whole answer of [`interpret::Work`] for this type: the confirmation
/// pair is driven through plan 3.3's stream by [`AnnotationWork`]'s methods
/// (the wired-phase precedent `interpret.rs` pins — return
/// [`interpret::Answered::EndedWith`] and the interpreter writes nothing
/// more), and EVERY other verb falls through verbatim.
impl interpret::Work for AnnotationWork {
    fn do_command(&mut self, command: Command, sink: &mut dyn EventSink) -> interpret::Answered {
        // The name comes from the command-table row BEFORE the match consumes
        // the command, so the `cmd` field of every event of these verbs names
        // the verb without a wire name being spelled here.
        let verb = command_name(&command);
        match command {
            Command::ListPending => {
                return self.run_list_pending(&verb, sink);
            }
            Command::ConfirmAnnotation(annotation, target) => {
                return self.run_confirm_annotation(&verb, &annotation, target, sink);
            }
            other => {
                return self.fallback.do_command(other, sink);
            }
        }
    }
}

impl AnnotationWork {
    /// Drive `list-pending` through its own command stream: read, fold, filter
    /// (empty `ref` AND confidence exactly [`link::CONF_PENDING`], decision
    /// D8), sort by annotation id, and answer the ONE `result` whose `pending`
    /// list carries `annotation`, `text`, `source` and `confidence` per entry.
    ///
    /// A corrupt line of `annotations.csv` is a `warn` log event and the
    /// listing continues over the rows that DID parse (the store treatment of
    /// `refine_work.rs` and `import_work.rs`). A missing file is the empty
    /// store `technical::view` reads too, and answers an empty `pending`.
    fn run_list_pending(&self, verb: &str, sink: &mut dyn EventSink) -> interpret::Answered {
        let annotations_path = self.data_dir.join(ANNOTATIONS_FILE);
        let text = match read_store_text(&annotations_path) {
            Err(complaint) => {
                let mut stream = writer::start(verb.to_string(), 0);
                end_with_io(&mut stream, sink, complaint);
                return interpret::Answered::EndedWith;
            }
            Ok(held) => held,
        };
        let (rows, read_errors) = store_sidefiles::read_annotations(&text);
        // The last-wins fold FIRST (the file is append-only): a superseded
        // pending row of a confirmed annotation is GONE from the listing,
        // which is the plan's acceptance "re-listing shows nothing".
        let surviving = store_sidefiles::last_wins_annotations(&rows);
        let mut pending: Vec<&Annotation> = Vec::<&Annotation>::new();
        for row in surviving.iter() {
            if row.r#ref.is_empty() && row.confidence == link::CONF_PENDING {
                pending.push(row);
            }
        }
        pending.sort_by(|left, right| left.id.cmp(&right.id));
        // The `total` the stream promises: one item per listed row. NO
        // `progress` line is written — the listing is one atomic read — and
        // `writer` allows a `total` larger than the items actually reported
        // (the corrupt-line `warn` events below are the only way this stream
        // has fewer items than it counted).
        let mut stream = writer::start(verb.to_string(), pending.len() as i64);
        for failure in read_errors.iter() {
            log_line(
                &mut stream,
                sink,
                LEVEL_WARN.to_string(),
                format!("{ANNOTATIONS_FILE}: {failure:?}"),
            );
        }
        let mut entries = Vec::<Value>::new();
        for row in pending.iter() {
            // The `confidence` renders as a JSON number EXACTLY like the
            // store's own `confidence.to_string()`: the very same `f64` the
            // store text parses back. A confidence no JSON number can hold
            // (never reachable for a pending row — 0.4 parses and
            // `Number::from_f64` succeeds for it, and a NaN compares unequal
            // to `CONF_PENDING` so it is never pending) would be a row this
            // listing cannot honestly show, so it is `warn`-logged and left
            // out rather than rendered as `null`.
            match serde_json::Number::from_f64(row.confidence) {
                None => {
                    log_line(
                        &mut stream,
                        sink,
                        LEVEL_WARN.to_string(),
                        format!(
                            "{ANNOTATIONS_FILE}: the confidence of annotation [{}] is not a JSON number, so the row is left out of the listing",
                            row.id
                        ),
                    );
                    continue;
                }
                Some(number) => {
                    let mut entry = Map::<String, Value>::new();
                    entry.insert("annotation".to_string(), Value::String(row.id.to_string()));
                    entry.insert("text".to_string(), Value::String(row.text.to_string()));
                    entry.insert("source".to_string(), Value::String(row.source.to_string()));
                    entry.insert("confidence".to_string(), Value::Number(number));
                    entries.push(Value::Object(entry));
                }
            }
        }
        let mut payload = Map::<String, Value>::new();
        payload.insert("pending".to_string(), Value::Array(entries));
        match writer::succeed(&mut stream, sink, &payload) {
            Err(_) => {}
            Ok(_) => {}
        }
        return interpret::Answered::EndedWith;
    }

    /// Drive `confirm-annotation` through its own command stream — the
    /// replacement-append the store contract needs, because `append_annotation`
    /// SKIPS a candidate whose base id is already on file (a confirmation
    /// would never land) while `data-files.md` ("Append-only rule") fixes the
    /// last-wins append [`store_sidefiles::replace_annotation`] implements.
    fn run_confirm_annotation(
        &self,
        verb: &str,
        annotation_id: &str,
        target: ConfirmTarget,
        sink: &mut dyn EventSink,
    ) -> interpret::Answered {
        let mut stream = writer::start(verb.to_string(), ITEMS_OF_A_CONFIRMATION);
        // (1) The annotations, as TEXT (the store helpers are text in / text
        // out). A missing file is the empty store; unreadable is a store
        // failure no log can undo.
        let annotations_path = self.data_dir.join(ANNOTATIONS_FILE);
        let text = match read_store_text(&annotations_path) {
            Err(complaint) => {
                end_with_io(&mut stream, sink, complaint);
                return interpret::Answered::EndedWith;
            }
            Ok(held) => held,
        };
        let (rows, read_errors) = store_sidefiles::read_annotations(&text);
        for failure in read_errors.iter() {
            log_line(
                &mut stream,
                sink,
                LEVEL_WARN.to_string(),
                format!("{ANNOTATIONS_FILE}: {failure:?}"),
            );
        }
        // (2) The annotation: the LAST-WINS fold first, then the base-match
        // [`id::matches_base`] shares with the store's idempotence rules — an
        // unknown or malformed id names no stored row and answers the code of
        // decision D6, touching NOTHING.
        let base = id::base_id_of_id(annotation_id);
        let surviving = store_sidefiles::last_wins_annotations(&rows);
        let mut position = None;
        for index in 0..surviving.len() {
            if id::matches_base(&surviving[index].id, &base) {
                position = Some(index);
                break;
            }
        }
        let current = match position {
            None => {
                end_with_reason(
                    &mut stream,
                    sink,
                    ErrorReason::Other("unknown-annotation".to_string()),
                    format!("no annotation with id [{annotation_id}] is stored"),
                );
                return interpret::Answered::EndedWith;
            }
            Some(found) => found,
        };
        // (3) The target. The `id` must EXACTLY match one stored transaction
        // (no base matching — the same rule and the same code `set-category`
        // answers for, D6); a `reject` needs no store at all and keeps the
        // annotation stored but ORPHAN (D8).
        let target_ref = match &target {
            ConfirmTarget::Id(transaction_id) => {
                let transactions_path = self.data_dir.join(TRANSACTIONS_FILE);
                let transactions_text = match read_store_text(&transactions_path) {
                    Err(complaint) => {
                        end_with_io(&mut stream, sink, complaint);
                        return interpret::Answered::EndedWith;
                    }
                    Ok(held) => held,
                };
                let (transactions, transaction_errors) =
                    store_transactions::read(&transactions_text);
                for failure in transaction_errors.iter() {
                    log_line(
                        &mut stream,
                        sink,
                        LEVEL_WARN.to_string(),
                        format!("{TRANSACTIONS_FILE}: {failure:?}"),
                    );
                }
                let mut found = false;
                for row in transactions.iter() {
                    if row.id == *transaction_id {
                        found = true;
                        break;
                    }
                }
                if !found {
                    end_with_reason(
                        &mut stream,
                        sink,
                        ErrorReason::Other("unknown-transaction".to_string()),
                        format!("no transaction with id [{transaction_id}] is stored"),
                    );
                    return interpret::Answered::EndedWith;
                }
                transaction_id.to_string()
            }
            ConfirmTarget::Reject => String::new(),
        };
        // (4) The replacement row: the SAME annotation with the new `ref` and
        // the confidence of the outcome (D8) — the id, text, items and source
        // are exactly what the extraction computed, and mail_annotate's id
        // hash excludes `ref` and `confidence` anyway, so the id survives.
        // The confidence constants of `link` are all in `0…1`, so
        // `from_parts`' clamping cannot move them.
        let confidence = match &target {
            ConfirmTarget::Id(_) => link::CONF_LINKED,
            ConfirmTarget::Reject => link::CONF_ORPHAN,
        };
        let candidate = Annotation {
            id: surviving[current].id.to_string(),
            r#ref: target_ref.to_string(),
            text: surviving[current].text.to_string(),
            items: surviving[current].items.to_vec(),
            source: surviving[current].source.to_string(),
            confidence: confidence,
        };
        // (5) The replacement-append, in memory, through the store helper.
        // The helper's typed render refusal is NOT reachable from this call
        // site — every field is parsed back out of the file it came from, and
        // no store line expresses a line break — but the arms stay total, and
        // a store row this module cannot re-render is a store failure (`io`),
        // not a wire parameter. NOTHING is written before the render holds.
        let (new_text, outcome) = match store_sidefiles::replace_annotation(&text, &candidate) {
            Err(codec) => {
                end_with_io(
                    &mut stream,
                    sink,
                    format!(
                        "the annotation of id [{annotation_id}] cannot be re-rendered as a line of {ANNOTATIONS_FILE}: {codec:?}"
                    ),
                );
                return interpret::Answered::EndedWith;
            }
            Ok(pair) => pair,
        };
        match outcome {
            store_sidefiles::ReplaceOutcome::Replaced => {
                match write_store_text(&annotations_path, &new_text) {
                    Err(complaint) => {
                        end_with_io(&mut stream, sink, complaint);
                        return interpret::Answered::EndedWith;
                    }
                    Ok(_) => {}
                }
            }
            store_sidefiles::ReplaceOutcome::Unknown => {
                // Defensive: the fold said the row exists moments ago. The
                // file is not locked against this one-line rename, so the row
                // being GONE between the read and the replace is the honest
                // answer, and NOTHING was written.
                end_with_reason(
                    &mut stream,
                    sink,
                    ErrorReason::Other("unknown-annotation".to_string()),
                    format!("no annotation with id [{annotation_id}] is stored"),
                );
                return interpret::Answered::EndedWith;
            }
            store_sidefiles::ReplaceOutcome::Skipped => {
                // The row on file already says exactly this (the same re-con-
                // firm, or a reject of an already-0.0 orphan): no byte moves,
                // and the command still answered `result` below.
            }
        }
        // (6) The terminal event: the doc's `core-event-result-confirm` line.
        // The candidate ids of a pending link are NOT in the payload — they
        // were never persisted, only the import's `log` event named them.
        let mut payload = Map::<String, Value>::new();
        payload.insert(
            "annotation".to_string(),
            Value::String(candidate.id.to_string()),
        );
        payload.insert("ref".to_string(), Value::String(target_ref));
        match writer::succeed(&mut stream, sink, &payload) {
            Err(_) => {}
            Ok(_) => {}
        }
        return interpret::Answered::EndedWith;
    }
}

// ---------------------------------------------------------------------------
// The store text helpers (text in / text out + one atomic write, exactly as
// refine_work.rs holds them — the two modules are independent layers).
// ---------------------------------------------------------------------------

/// The whole text of `path`, empty when it is NOT there (an unwritten store
/// file is an empty store, the rule `technical::view::read_optional` applies
/// too), and the complaint when it is there-but-unreadable.
fn read_store_text(path: &Path) -> Result<String, String> {
    match std::fs::read_to_string(path) {
        Err(reason) => {
            if reason.kind() == std::io::ErrorKind::NotFound {
                return Ok(String::new());
            }
            return Err(format!(
                "[{}] could not be read: {reason}",
                path.to_string_lossy()
            ));
        }
        Ok(text) => {
            return Ok(text);
        }
    }
}

/// One [`fs_atomic::write_atomic`] of one store text. A failure is the
/// complaint the caller ends its command with.
fn write_store_text(path: &Path, text: &str) -> Result<(), String> {
    match fs_atomic::write_atomic(path, text) {
        Err(reason) => {
            return Err(format!(
                "[{}] could not be written: {}",
                path.to_string_lossy(),
                write_failure_text(&reason)
            ));
        }
        Ok(_) => {
            return Ok(());
        }
    }
}

/// The text of one [`fs_atomic::WriteError`] — typed data and no `Display`,
/// like every typed error of this core, so rendering it is the caller's job
/// (the function `import_work.rs` and `refine_work.rs` document for the same
/// variants).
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

/// One `log` event of the running command; a refusal of the stream (already
/// ended, or a cancel seen) is not a second failure this command could report
/// anywhere (the same treatment `analysis_work.rs` gives).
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

/// End the command with the ONE `error` event of the given code and text.
fn end_with_reason(
    stream: &mut writer::CommandStream,
    sink: &mut dyn EventSink,
    reason: ErrorReason,
    text: String,
) {
    match writer::fail(stream, sink, reason, text) {
        Err(_) => {}
        Ok(_) => {}
    }
}

/// End the command with the documented `io` code: a store file this command
/// could not read or write is a store failure no log can undo (the choice
/// `import_work.rs` and `refine_work.rs` make for the same case).
fn end_with_io(stream: &mut writer::CommandStream, sink: &mut dyn EventSink, complaint: String) {
    end_with_reason(stream, sink, ErrorReason::Io, complaint);
}

// ============================================================================
// Tests
// ============================================================================

/// The trait the tests call [`AnnotationWork::do_command`] through.
#[cfg(test)]
use super::interpret::Work;

// The types the tests name (the production half of the module imports what it
// needs above).
#[cfg(test)]
use crate::domain::annotation::from_parts;
#[cfg(test)]
use crate::domain::transaction;
/// The SCRATCH PARENT of this module, MODULE-PRIVATE like every other store
/// and transport module's, so no test's cleanup can delete another module's
/// scratch tree. NOTE (recorded as a finding for the hygiene gate): the
/// root-level gate `find . -maxdepth 1 -name 'test-scratch*'` cannot see this
/// directory, which lives below `core/`; the deeper `find . -name
/// 'test-scratch*'` is what checks a core-package unit-test scratch tree.
#[cfg(test)]
const SCRATCH_PARENT: &str = "test-scratch-annotation-work";

/// The scratch ROOT of one test PROCESS: `test-scratch-annotation-work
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
        "cannot create the annotation work test scratch directory after {SCRATCH_CREATE_ATTEMPTS} attempts: {}",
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

/// Write `text` to `<store>/<rel>`, creating the directory of `rel` first.
#[cfg(test)]
fn write_file(store: &std::path::PathBuf, rel: &str, text: &str) {
    let path = store.join(rel);
    match path.parent() {
        None => {}
        Some(parent) => match std::fs::create_dir_all(parent) {
            Err(reason) => {
                panic!("cannot create an annotation-work fixture directory: {reason}");
            }
            Ok(_) => {}
        },
    }
    match std::fs::write(&path, text) {
        Err(reason) => {
            panic!("cannot write an annotation-work fixture: {reason}");
        }
        Ok(_) => {}
    }
}

/// The whole text of `path`, empty when it is not there.
#[cfg(test)]
fn read_text(path: &std::path::PathBuf) -> String {
    match std::fs::read_to_string(path) {
        Err(_) => {
            return String::new();
        }
        Ok(held) => {
            return held;
        }
    }
}

/// The three forms the pending pair works on: one PENDING row (0.4, empty
/// ref), one ORPHAN (0.0, empty ref), one LINKED (0.9, ref `tx0000linked`).
/// Built through [`store_sidefiles::append_annotation`] of `from_parts`
/// values, exactly the way the import path builds the store, and written to
/// `<store>/annotations.csv`.
#[cfg(test)]
fn seed_annotations(store: &std::path::PathBuf) {
    let mut text = String::new();
    for held in [
        from_parts(
            "ann0000pnd1".to_string(),
            "".to_string(),
            "PayPal payment to PENDING".to_string(),
            "1x thing".to_string(),
            "mail_x.mbox".to_string(),
            link::CONF_PENDING,
        ),
        from_parts(
            "ann0000orph".to_string(),
            "".to_string(),
            "PayPal payment to ORPHAN".to_string(),
            "".to_string(),
            "mail_x.mbox".to_string(),
            link::CONF_ORPHAN,
        ),
        from_parts(
            "ann0000lnked".to_string(),
            "tx0000linked".to_string(),
            "PayPal payment to LINKED".to_string(),
            "".to_string(),
            "mail_x.mbox".to_string(),
            link::CONF_LINKED,
        ),
    ]
    .iter()
    {
        match store_sidefiles::append_annotation(&text, held) {
            Err(reason) => {
                panic!("the annotation-work fixture row is rejected: {reason:?}");
            }
            Ok(pair) => {
                text = pair.0;
            }
        }
    }
    write_file(store, "annotations.csv", &text);
}

/// The fixture data directory: the seeded `annotations.csv` plus a
/// `transactions.csv` holding the two transaction ids the scenarios use.
#[cfg(test)]
fn fixture_store(name: String) -> std::path::PathBuf {
    let store = scratch(name);
    seed_annotations(&store);
    let mut text = String::new();
    for holder in ["CONFIRM TARGET", "OTHER TX"].iter() {
        let row = match transaction::from_stored(
            "unused",
            "2024-01-03",
            -100,
            "EUR",
            holder,
            "TARGET",
            "test",
        ) {
            Err(reason) => {
                panic!("the annotation-work fixture row is rejected: {reason:?}");
            }
            Ok(held) => held,
        };
        match store_transactions::append(&text, &row) {
            Err(reason) => {
                panic!("the annotation-work fixture row cannot be appended: {reason:?}");
            }
            Ok(pair) => {
                text = pair.0;
            }
        }
    }
    write_file(&store, "transactions.csv", &text);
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

/// The typed events of the collected frames.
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
                    "the frame [{frame}] of the annotation work does not read back as one event of the protocol",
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

/// The `code` of the ONE `error` event; empty when the session wrote none.
#[cfg(test)]
fn code_of(events: &Vec<proto::event::Event>) -> String {
    for event in events.iter() {
        match event {
            proto::event::Event::Error(_, reason, _) => {
                return proto::event::reason_name(reason);
            }
            _ => {}
        }
    }
    return String::new();
}

/// The `text` of the ONE `error` event; empty when the session wrote none.
#[cfg(test)]
fn error_text_of(events: &Vec<proto::event::Event>) -> String {
    for event in events.iter() {
        match event {
            proto::event::Event::Error(_, _, text) => {
                return text.to_string();
            }
            _ => {}
        }
    }
    return String::new();
}

/// The `level`s of every `log` event.
#[cfg(test)]
fn levels_of(events: &Vec<proto::event::Event>) -> Vec<String> {
    let mut levels = Vec::<String>::new();
    for event in events.iter() {
        match event {
            proto::event::Event::Log(level, _) => {
                levels.push(level.to_string());
            }
            _ => {}
        }
    }
    return levels;
}

/// The `pending` array of the ONE `result` event as
/// `(annotation, text, source, confidence)` tuples; an empty vector when the
/// session wrote no result with a `pending` key.
#[cfg(test)]
fn pending_of(events: &Vec<proto::event::Event>) -> Vec<(String, String, String, f64)> {
    for event in events.iter() {
        match event {
            proto::event::Event::Result(_, payload) => {
                let mut held = Vec::<(String, String, String, f64)>::new();
                match payload.get("pending") {
                    None => {
                        return held;
                    }
                    Some(Value::Array(items)) => {
                        for item in items.iter() {
                            match item.as_object() {
                                None => {
                                    panic!("a pending entry is not an object: {item:?}");
                                }
                                Some(object) => {
                                    let annotation = object["annotation"]
                                        .as_str()
                                        .unwrap_or_default()
                                        .to_string();
                                    let text =
                                        object["text"].as_str().unwrap_or_default().to_string();
                                    let source =
                                        object["source"].as_str().unwrap_or_default().to_string();
                                    let confidence = object["confidence"].as_f64().unwrap_or(0.0);
                                    held.push((annotation, text, source, confidence));
                                }
                            }
                        }
                    }
                    Some(other) => {
                        panic!("the pending payload is not an array: {other:?}");
                    }
                }
                return held;
            }
            _ => {}
        }
    }
    return Vec::<(String, String, String, f64)>::new();
}

/// The payload field of the ONE `result` event, as text; empty when the
/// session wrote no result carrying the key.
#[cfg(test)]
fn result_field(events: &Vec<proto::event::Event>, key: &str) -> String {
    for event in events.iter() {
        match event {
            proto::event::Event::Result(_, payload) => match payload.get(key) {
                None => {}
                Some(Value::String(held)) => {
                    return held.to_string();
                }
                Some(other) => {
                    return other.to_string();
                }
            },
            _ => {}
        }
    }
    return String::new();
}

/// Run ONE command through the production pair
/// (`AnnotationWork::new(store, AnalysisWork::new(store))`) and return the
/// decoded events.
#[cfg(test)]
fn drive(store: &std::path::PathBuf, command: Command) -> Vec<proto::event::Event> {
    let mut work = AnnotationWork::new(store.to_path_buf(), AnalysisWork::new(store.to_path_buf()));
    let mut out = collecting();
    let answered = work.do_command(command, &mut out);
    assert!(answered == interpret::Answered::EndedWith);
    return events_of(&out.frames);
}

/// The transaction ids of the fixture store, in file order.
#[cfg(test)]
fn stored_ids(store: &std::path::PathBuf) -> Vec<String> {
    let (rows, _) = store_transactions::read(&read_text(&store.join("transactions.csv")));
    let mut ids = Vec::<String>::new();
    for row in rows.iter() {
        ids.push(row.id.to_string());
    }
    return ids;
}

/// The fold of `<store>/annotations.csv` through the store's own readers.
#[cfg(test)]
fn folded_annotations(store: &std::path::PathBuf) -> Vec<Annotation> {
    let (rows, errors) =
        store_sidefiles::read_annotations(&read_text(&store.join("annotations.csv")));
    assert!(
        errors.len() == 0,
        "the fixture annotations.csv does not read clean: {errors:?}"
    );
    return store_sidefiles::last_wins_annotations(&rows);
}

/// A snapshot of every file below `dir` as `(relative path, text)` pairs.
#[cfg(test)]
fn snapshot(dir: &std::path::PathBuf) -> Vec<(String, String)> {
    let mut held = Vec::<(String, String)>::new();
    let mut left = vec![dir.to_path_buf()];
    while left.len() > 0 {
        let current = left.remove(0);
        match std::fs::read_dir(&current) {
            Err(_) => {
                continue;
            }
            Ok(entries) => {
                for entry in entries {
                    match entry {
                        Err(_) => {
                            continue;
                        }
                        Ok(handle) => {
                            let path = handle.path();
                            if path.is_dir() {
                                left.push(path.to_path_buf());
                            } else {
                                let name = path.to_string_lossy().to_string();
                                held.push((name.to_string(), read_text(&path)));
                            }
                        }
                    }
                }
            }
        }
    }
    held.sort();
    return held;
}

#[test]
fn list_pending_reports_only_pending_rows() {
    // One PENDING row survives the fold of the three seeded forms: the filter
    // is the last-wins fold (D8), NOT the empty ref alone — the orphan row's
    // confidence 0.0 is not the pending confidence 0.4, and the linked row's
    // non-empty ref is not pending either.
    let store = fixture_store("list_pending_reports_only_pending_rows".to_string());
    let events = drive(&store, Command::ListPending);
    assert!(kinds_of(&events) == ["result".to_string()].to_vec());
    let listed = pending_of(&events);
    assert!(listed.len() == 1, "the pending list is {listed:?}");
    assert!(listed[0].0 == "ann0000pnd1".to_string());
    assert!(listed[0].1 == "PayPal payment to PENDING".to_string());
    assert!(listed[0].2 == "mail_x.mbox".to_string());
    // The confidence renders as a JSON number exactly like the store renders
    // it — the very same f64 parses back from the `0.4` of the line.
    assert!(listed[0].3 == link::CONF_PENDING);
    assert!(listed[0].3 == 0.4);
    scratch_release(&store);
}

#[test]
fn confirm_writes_the_link_and_it_vanishes_from_pending() {
    // The confirm answer names the annotation and the target, the replacement
    // row is the LAST entry for the id, and the re-listing shows nothing
    // (the plan's acceptance, and the last-wins fold doing its one job).
    let store = fixture_store("confirm_writes_the_link_and_it_vanishes_from_pending".to_string());
    let target = stored_ids(&store)[0].to_string();
    let events = drive(
        &store,
        Command::ConfirmAnnotation(
            "ann0000pnd1".to_string(),
            ConfirmTarget::Id(target.to_string()),
        ),
    );
    assert!(kinds_of(&events) == ["result".to_string()].to_vec());
    assert!(result_field(&events, "annotation") == "ann0000pnd1".to_string());
    assert!(result_field(&events, "ref") == target);
    // The store side: the fold sees the linked replacement, and the OLD
    // pending row stayed in the file (append-only — the superseded line).
    let folded = folded_annotations(&store);
    let row = folded
        .iter()
        .find(|annotation| annotation.id == "ann0000pnd1".to_string())
        .unwrap();
    assert!(row.r#ref == target);
    assert!(row.confidence == link::CONF_LINKED);
    let (rows, _) = store_sidefiles::read_annotations(&read_text(&store.join("annotations.csv")));
    assert!(
        rows.len() == 4,
        "the superseded pending row must stay in the file, one replacement appended"
    );
    // Re-listing shows nothing.
    let events = drive(&store, Command::ListPending);
    assert!(pending_of(&events).len() == 0);
    scratch_release(&store);
}

#[test]
fn reject_keeps_the_annotation_orphaned_and_off_the_pending_list() {
    // D8: "rejecting keeps the annotation orphan" — an empty ref and the
    // orphan confidence, stored, and gone from the pending listing.
    let store =
        fixture_store("reject_keeps_the_annotation_orphaned_and_off_the_pending_list".to_string());
    let events = drive(
        &store,
        Command::ConfirmAnnotation("ann0000pnd1".to_string(), ConfirmTarget::Reject),
    );
    assert!(kinds_of(&events) == ["result".to_string()].to_vec());
    assert!(result_field(&events, "annotation") == "ann0000pnd1".to_string());
    assert!(result_field(&events, "ref") == "");
    let folded = folded_annotations(&store);
    let row = folded
        .iter()
        .find(|annotation| annotation.id == "ann0000pnd1".to_string())
        .unwrap();
    assert!(row.r#ref == "");
    assert!(row.confidence == link::CONF_ORPHAN);
    assert!(pending_of(&drive(&store, Command::ListPending)).len() == 0);
    // Rejecting the SAME annotation again (already an 0.0 orphan) is the
    // byte-unchanged Skipped path, and still answers `result`.
    let before = read_text(&store.join("annotations.csv"));
    let events = drive(
        &store,
        Command::ConfirmAnnotation("ann0000pnd1".to_string(), ConfirmTarget::Reject),
    );
    assert!(kinds_of(&events) == ["result".to_string()].to_vec());
    assert!(read_text(&store.join("annotations.csv")) == before);
    scratch_release(&store);
}

#[test]
fn unknown_annotation_and_unknown_target_transaction_are_reported_without_touching_any_file() {
    // Decision D6: the pinned codes, and BEFORE/AFTER byte snapshots of the
    // whole data directory show no new and no changed file.
    let store = fixture_store("unknown_annotation_is_reported".to_string());
    let before = snapshot(&store);
    let events = drive(
        &store,
        Command::ConfirmAnnotation("annffffffff".to_string(), ConfirmTarget::Reject),
    );
    assert!(kinds_of(&events) == ["error".to_string()].to_vec());
    assert!(code_of(&events) == "unknown-annotation".to_string());
    assert!(error_text_of(&events).contains("annffffffff"));
    assert!(snapshot(&store) == before);
    let events = drive(
        &store,
        Command::ConfirmAnnotation(
            "ann0000pnd1".to_string(),
            ConfirmTarget::Id("ffffffffffff".to_string()),
        ),
    );
    assert!(kinds_of(&events) == ["error".to_string()].to_vec());
    assert!(code_of(&events) == "unknown-transaction".to_string());
    assert!(error_text_of(&events).contains("ffffffffffff"));
    assert!(snapshot(&store) == before);
    // A malformed candidate id (no base on file) is unknown-annotation too.
    let events = drive(
        &store,
        Command::ConfirmAnnotation("not an id at all".to_string(), ConfirmTarget::Reject),
    );
    assert!(code_of(&events) == "unknown-annotation".to_string());
    assert!(snapshot(&store) == before);
    scratch_release(&store);
}

#[test]
fn second_identical_confirm_changes_no_bytes_and_still_answers_result() {
    // The `Skipped` path of `replace_annotation`: the last row for the id
    // re-renders byte-identically to the candidate, so no line is appended,
    // no byte moves, and the command is NOT an error.
    let store = fixture_store("second_identical_confirm_changes_no_bytes".to_string());
    let target = stored_ids(&store)[0].to_string();
    let events = drive(
        &store,
        Command::ConfirmAnnotation(
            "ann0000pnd1".to_string(),
            ConfirmTarget::Id(target.to_string()),
        ),
    );
    assert!(kinds_of(&events) == ["result".to_string()].to_vec());
    let after_first = read_text(&store.join("annotations.csv"));
    let events = drive(
        &store,
        Command::ConfirmAnnotation(
            "ann0000pnd1".to_string(),
            ConfirmTarget::Id(target.to_string()),
        ),
    );
    assert!(kinds_of(&events) == ["result".to_string()].to_vec());
    assert!(result_field(&events, "ref") == target);
    assert!(read_text(&store.join("annotations.csv")) == after_first);
    scratch_release(&store);
}

#[test]
fn relinking_an_already_linked_annotation_is_legal_and_replaces_the_last_row() {
    // The other half of last-wins consistency: confirm takes an ALREADY
    // linked annotation to a different target, and the fold shows the new
    // link (the architecture names no rule against relinking).
    let store = fixture_store("relinking_an_already_linked_annotation_is_legal".to_string());
    let ids = stored_ids(&store);
    let events = drive(
        &store,
        Command::ConfirmAnnotation(
            "ann0000lnked".to_string(),
            ConfirmTarget::Id(ids[1].to_string()),
        ),
    );
    assert!(kinds_of(&events) == ["result".to_string()].to_vec());
    assert!(result_field(&events, "ref") == ids[1]);
    let folded = folded_annotations(&store);
    let row = folded
        .iter()
        .find(|annotation| annotation.id == "ann0000lnked".to_string())
        .unwrap();
    assert!(row.r#ref == ids[1]);
    assert!(row.confidence == link::CONF_LINKED);
    scratch_release(&store);
}

#[test]
fn corrupt_rows_are_warn_logged_and_the_readable_rows_still_list() {
    // The store treatment of `refine_work.rs`: a broken line never aborts a
    // listing, it becomes a `warn` event and the rows that parsed survive.
    let store = fixture_store("corrupt_rows_are_warn_logged".to_string());
    let text = read_text(&store.join("annotations.csv"));
    let broken = format!("{text}ann0000bad1;\"never closed\n");
    write_file(&store, "annotations.csv", &broken);
    let events = drive(&store, Command::ListPending);
    assert!(kinds_of(&events) == ["log".to_string(), "result".to_string()].to_vec());
    assert!(levels_of(&events) == ["warn".to_string()].to_vec());
    let listed = pending_of(&events);
    assert!(listed.len() == 1);
    assert!(listed[0].0 == "ann0000pnd1".to_string());
    scratch_release(&store);
}

#[test]
fn a_store_without_any_store_files_answers_an_empty_pending_and_refuses_the_id() {
    // The empty store: a missing `annotations.csv` is the empty store
    // `technical::view` reads too — an empty `pending` — and a confirmation
    // names no annotation, so nothing is created and `unknown-annotation`
    // answers.
    let store = scratch("empty_store_answers_empty_pending".to_string());
    let before = snapshot(&store);
    let events = drive(&store, Command::ListPending);
    assert!(kinds_of(&events) == ["result".to_string()].to_vec());
    assert!(pending_of(&events).len() == 0);
    assert!(snapshot(&store) == before);
    let events = drive(
        &store,
        Command::ConfirmAnnotation("ann0000pnd1".to_string(), ConfirmTarget::Reject),
    );
    assert!(code_of(&events) == "unknown-annotation".to_string());
    assert!(snapshot(&store) == before);
    scratch_release(&store);
}

#[test]
fn every_other_verb_falls_through_to_the_untouched_chain() {
    // Decision D5: the wrapper changes NOTHING about the verbs it does not
    // own. `set-category` is still owned by the refine work ABOVE this layer,
    // and from HERE it is refused by `interpret::WiredNowhere` with the `io`
    // code naming plan item 6.2 (the refusal table D7 pins stays the
    // contract). `analyze` reaches `AnalysisWork`'s own answer.
    let store = fixture_store("every_other_verb_falls_through_to_the_untouched_chain".to_string());
    let mut work = AnnotationWork::new(store.to_path_buf(), AnalysisWork::new(store.to_path_buf()));
    let mut out = collecting();
    let answered = work.do_command(
        Command::SetCategory(
            "anything".to_string(),
            "anything".to_string(),
            "user".to_string(),
        ),
        &mut out,
    );
    match answered {
        interpret::Answered::AnswerWith(reason, text) => {
            assert!(proto::event::reason_name(&reason) == "io".to_string());
            assert!(text.contains("plan item 6.2"));
        }
        interpret::Answered::EndedWith => {
            panic!("set-category was answered by a stream this layer never opened");
        }
    }
    assert!(out.frames.len() == 0);
    scratch_release(&store);
}
