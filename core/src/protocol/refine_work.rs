//! The `set-category` and `add-category` commands wired into the interpreter —
//! plan item 6.2, requirement R004 (`doc/architecture/architecture.md`,
//! "Requirements Overview": "A correction made
//! by the user is stored as an override *and* teaches a rule that is applied to
//! existing and future transactions.").
//!
//! [`interpret::WiredNowhere`] refused `set-category` with the `io` code naming
//! this plan item; this module is what it deferred. [`RefineWork`] is the
//! [`interpret::Work`] the production daemon and pipe sessions are handed (see
//! `core/src/main.rs`): it owns `set-category`, drives it through plan 3.3's
//! [`writer`] primitives exactly the way [`crate::protocol::import_work::ImportWork`] drives
//! `import` and [`crate::protocol::analysis_work::AnalysisWork`] drives `analyze`/`report` (the
//! wired-phase precedent `interpret.rs` pins — `writer::start`, [`writer::log`],
//! [`writer::succeed`], [`writer::fail`], returning
//! [`interpret::Answered::EndedWith`] so the interpreter writes nothing more),
//! and delegates EVERY other verb to the `fallback` [`interpret::Work`] (decision
//! D5: one new layer per plan item, so the chain is
//! `RefineWork → AnalysisWork → ImportWork → interpret::WiredNowhere` and the
//! refusal table of that fallback stays the contract it is). The
//! [`interpret::Work`] seam is NOT widened (phase-4 amendment A6 still holds).
//!
//! What the command does is the Runtime View of `architecture.md`
//! ("Refinement of a classification (R004)") and
//! the contract of `doc/architecture/core-protocol.md` ("Commands", the
//! `core-command-set-category` / `core-event-result-affected` pair):
//!
//! * the correction is stored as an `overrides.csv` record FIRST, through
//!   [`store_sidefiles::append_override`] — append-only, a fully identical
//!   record is skipped, a newer one for the same id is appended and the LAST
//!   entry wins on read (`data-files.md`) — because a correction the user made
//!   must survive even a learning step that refuses;
//! * a rule is THEN learned from the seed with [`learn::propose_rule`] and, when
//!   the proposal is accepted, its rendered text ([`learn::rule_to_text`], which
//!   round-trips through [`crate::domain::rule::parse_rules`] for the canonical
//!   proposals `learn` produces) is appended to `rules/90-learned.txt` — the ONE
//!   file the core appends to (`data-files.md`, "Append-only rule");
//! * the command answers ONE `result` whose payload is `affected`, "the number
//!   of transactions the learned rule now covers" — the affected count
//!   [`learn`] computed, seed included, and `0` when learning was refused, in
//!   which case the override still worked (`architecture.md`, "Classification
//!   is Derived, never Stored": "The category of a transaction is a pure
//!   function of (transaction, rules, overrides). Nothing stores a category");
//! * an id that names no stored transaction, a category the tree of
//!   `categories.csv` does not name, and a wire parameter no store line can hold
//!   (a `reason` carrying a line break) are answered with the ONE `error` event
//!   whose code is `unknown-transaction` / `unknown-category` /
//!   `invalid-parameter` (decision D6 for the first two, the cycle-2 review
//!   decision I2 for the third — `ErrorReason::Other`, documented in the error
//!   section of `core-protocol.md` by this same task). The first two are checked
//!   BEFORE a store file is opened, the third while the override text is still
//!   only in memory: every one of them touches NO data file at all.
//!
//! Every write of the two files is [`fs_atomic::write_atomic`], i.e. text in /
//! text out with the store helpers: the existing text is read, the new line is
//! appended in memory, and the whole text is written atomically (write
//! temporary, keep `<path>.bak`, rename) the way `import_work.rs` does. There is
//! no append helper in `fs_atomic`, and `write_atomic` creates the target
//! directory when missing, which is what makes the absent `rules/` directory of
//! a fresh data directory work.

use std::path::Path;
use std::path::PathBuf;

use proto::command::Command;
use proto::command::command_name;
use proto::event::ErrorReason;
use serde_json::Map;
use serde_json::Value;

#[cfg(test)]
use super::analysis_work::AnalysisWork;
use super::interpret;
use super::writer;
use super::writer::EventSink;
use crate::domain::category;
use crate::domain::classify::Override;
use crate::domain::learn;
use crate::technical::analyse_categories;
use crate::technical::analyse_categories::UNKNOWN_LABEL;
use crate::technical::fs_atomic;
use crate::technical::store_sidefiles;
use crate::technical::store_transactions;

/// The store file of `doc/architecture/data-files.md` holding the overrides
/// (columns `id;category;reason`). No shared constant names it: `import_work.rs`
/// holds its own four, so this module owns this one.
const OVERRIDES_FILE: &str = "overrides.csv";

/// The name of the ONE rule file the core appends to
/// (`doc/architecture/data-files.md`, "Append-only rule" and the "rules/*"
/// section).
const LEARNED_RULES_FILE: &str = "90-learned.txt";

/// The subdirectory of the data directory holding the rule files
/// (`data-files.md`: `rules/90-learned.txt`).
const RULES_DIR: &str = "rules";

/// The store file holding the transactions the correction names.
const TRANSACTIONS_FILE: &str = "transactions.csv";

/// The store file holding the category tree (`doc/architecture/data-files.md`,
/// section "`categories.csv`"): `add-category` appends to it and NEVER rewrites
/// the bytes already in it (D28).
const CATEGORIES_FILE: &str = "categories.csv";

/// The `total` this command promises its stream: one appended category, one
/// item. NO `progress` event is written — the whole command is one atomic
/// decision — and `writer` allows a `total` larger than the items actually
/// reported.
const ITEMS_OF_A_CATEGORY: i64 = 1;

/// The `level` of the `log` events of this command: a corrupt store line, a
/// `categories.csv` complaint and a write failure are all too important for
/// `info` and too soft for a hard failure (the same level `import_work.rs`
/// uses).
const LEVEL_WARN: &str = "warn";

/// The `total` this command promises its stream: one correction, one item.
/// NO `progress` event is written — the whole command is one atomic decision —
/// and `writer` allows a `total` larger than the items actually reported.
const ITEMS_OF_A_CORRECTION: i64 = 1;

/// The work behind the `set-category` verb of the command table, plus the whole
/// rest of the command table (`analyze`/`report` through [`super::analysis_work::AnalysisWork`],
/// `import` through `ImportWork`, everything else through
/// [`interpret::WiredNowhere`]).
///
/// The data directory it is handed is the anchor every store file is opened
/// through — the SAME `--data-dir=` the daemon threads through
/// `core/src/main.rs` and `technical::transport`.
pub struct RefineWork {
    /// The data directory of this daemon instance: the store the correction
    /// reads (`transactions.csv`, `categories.csv`) and the store it writes
    /// (`overrides.csv`, `rules/90-learned.txt`).
    data_dir: PathBuf,
    /// Every verb but `set-category` (decision D5: the wrapper keeps the
    /// existing chain intact and changes one line at each injection site).
    /// Typed as the [`interpret::Work`] TRAIT, not as `AnalysisWork`, because
    /// plan item 6.3 grew the chain one layer deeper: `core/src/main.rs` now
    /// hands `AnnotationWork::new(data_dir, AnalysisWork::new(data_dir))` as
    /// this fallback, and any other verb's refusal table stays the contract it
    /// is.
    fallback: Box<dyn interpret::Work>,
}

impl RefineWork {
    /// The refine work reading from and writing to the data directory
    /// `data_dir`; every other verb goes to the [`interpret::Work`] `fallback`
    /// (in production the chain's next layer, `AnnotationWork`).
    pub fn new<F: interpret::Work + 'static>(data_dir: PathBuf, fallback: F) -> RefineWork {
        return RefineWork {
            data_dir: data_dir,
            fallback: Box::new(fallback),
        };
    }
}

/// The whole answer of [`interpret::Work`] for this type: `set-category` is
/// driven through plan 3.3's stream by [`RefineWork::run_set_category`] (the
/// wired-phase precedent of `interpret.rs`), and EVERY other verb falls through
/// to the `fallback` [`super::analysis_work::AnalysisWork`] verbatim — which in turn falls through to `ImportWork`
/// and to [`interpret::WiredNowhere`] — so the codes, the `cmd` fields and the
/// plan-item-naming texts of those refusals are exactly what the pinned tests
/// of those types already assert.
impl interpret::Work for RefineWork {
    fn do_command(&mut self, command: Command, sink: &mut dyn EventSink) -> interpret::Answered {
        // The name comes from the command-table row BEFORE the match consumes
        // the command, so the `cmd` field of every event of this verb names the
        // verb without a wire name being spelled here (the rule
        // `interpret::serve` states for the seam).
        let verb = command_name(&command);
        match command {
            Command::SetCategory(id, category, reason) => {
                return self.run_set_category(&verb, &id, &category, &reason, sink);
            }
            Command::AddCategory(name, parent) => {
                return self.run_add_category(&verb, &name, parent, sink);
            }
            other => {
                return self.fallback.as_mut().do_command(other, sink);
            }
        }
    }
}

impl RefineWork {
    /// Drive the WHOLE `set-category` command through its own command stream —
    /// the wired-phase claim of [`interpret::Answered::EndedWith`]: this method
    /// writes the terminal event whatever it is (`result` or `error`) and the
    /// interpreter adds nothing.
    ///
    /// The ORDER of the two writes is not free: the override is stored BEFORE
    /// the rule is learned, so a correction the user made is never lost because
    /// [`learn`] found nothing to generalize (R004's "stored as an override
    /// *and* teaches a rule" — the "and" is a conjunction, not a precondition).
    fn run_set_category(
        &self,
        verb: &str,
        id: &str,
        category: &str,
        reason: &str,
        sink: &mut dyn EventSink,
    ) -> interpret::Answered {
        let mut stream = writer::start(verb.to_string(), ITEMS_OF_A_CORRECTION);
        // (1) The transactions of the store, as TEXT (the store helpers are text
        // in / text out). A file that is NOT there is the empty store the way
        // `technical::view` reads it; a file that cannot be read at all is a
        // store failure no log can undo.
        let transactions_path = self.data_dir.join(TRANSACTIONS_FILE);
        let text = match read_store_text(&transactions_path) {
            Err(complaint) => {
                end_with_io(&mut stream, sink, complaint);
                return interpret::Answered::EndedWith;
            }
            Ok(held) => held,
        };
        let (rows, read_errors) = store_transactions::read(&text);
        // Corrupt lines are a `warn` log event and the command continues on the
        // rows that DID parse (`import_work.rs`'s treatment of a broken store).
        for failure in read_errors.iter() {
            log_line(
                &mut stream,
                sink,
                LEVEL_WARN.to_string(),
                format!("transactions.csv: {failure:?}"),
            );
        }
        // (2) The seed: EXACT id equality, no base matching (an override names
        // one occurrence of a duplicate pair, and `classify` matches the same
        // way). Not found answers the `error` of decision D6 and touches
        // NOTHING.
        let mut position = None;
        for index in 0..rows.len() {
            if rows[index].id == id {
                position = Some(index);
                break;
            }
        }
        let seed = match position {
            None => {
                end_with_reason(
                    &mut stream,
                    sink,
                    ErrorReason::Other("unknown-transaction".to_string()),
                    format!("no transaction with id [{id}] is stored"),
                );
                return interpret::Answered::EndedWith;
            }
            Some(found) => found,
        };
        // (3) The category has to name a node of the tree of `categories.csv`
        // (decision D6). A missing, unreadable or unparseable `categories.csv`
        // leaves the EMPTY tree, which names no path, so the refusal is also
        // what a store without categories gets; the complaint of reading it is
        // logged first.
        let (tree, complaints) = analyse_categories::category_tree_at(&self.data_dir);
        for complaint in complaints.iter() {
            log_line(
                &mut stream,
                sink,
                LEVEL_WARN.to_string(),
                complaint.to_string(),
            );
        }
        if !category::is_valid(&tree, category) {
            end_with_reason(
                &mut stream,
                sink,
                ErrorReason::Other("unknown-category".to_string()),
                format!("the category [{category}] is not a node of the tree of categories.csv"),
            );
            return interpret::Answered::EndedWith;
        }
        // (4) THE OVERRIDE FIRST, and only then the rule (R004). The append is
        // the store helper's: a fully identical record is skipped (the second
        // identical `set-category` of the same correction changes no byte), a
        // newer record for the same id is appended after it, last wins. The
        // helper's one typed refusal IS reachable — through the wire, not through
        // the CLI (`set-category` always sends the fixed `reason` "user", D12):
        // a `reason` carrying a line break is what makes `csv::render_record`
        // refuse the record. The refusal happens IN MEMORY, before any
        // `write_store_text`, so this error path writes nothing either.
        let entry = Override {
            id: id.to_string(),
            category: category.to_string(),
            reason: reason.to_string(),
        };
        let overrides_path = self.data_dir.join(OVERRIDES_FILE);
        let existing = match read_store_text(&overrides_path) {
            Err(complaint) => {
                end_with_io(&mut stream, sink, complaint);
                return interpret::Answered::EndedWith;
            }
            Ok(held) => held,
        };
        let (new_text, outcome) = match store_sidefiles::append_override(&existing, &entry) {
            Err(codec) => {
                // Cycle-2 review decision I2: a parameter the user handed that no
                // store line can hold is a MALFORMED PARAMETER, not a store
                // failure, so it is answered with its OWN documented code
                // `invalid-parameter` (core-protocol.md, error section) next to
                // `unknown-transaction` and `unknown-category` — never with the
                // `io` of a broken disk, which is also the code that used to name
                // the dead branch below. The text names the offending parameter:
                // of the three values the helper renders, `id` matched a parsed
                // row of `transactions.csv` and `category` a node of the tree of
                // `categories.csv`, and neither store format expresses a line
                // break, so `reason` is the only one that can get here.
                end_with_reason(
                    &mut stream,
                    sink,
                    ErrorReason::Other("invalid-parameter".to_string()),
                    parameter_refusal_text(&codec, id),
                );
                return interpret::Answered::EndedWith;
            }
            Ok(pair) => pair,
        };
        if outcome == store_sidefiles::AppendOutcome::Appended {
            match write_store_text(&overrides_path, &new_text) {
                Err(complaint) => {
                    end_with_io(&mut stream, sink, complaint);
                    return interpret::Answered::EndedWith;
                }
                Ok(_) => {}
            }
        }
        // (5) The rule: `learn` proposes, this module writes (learn.rs: the
        // technical layer's job). A refusal is not a failure — the override
        // above already fixed that transaction — and reports `affected` 0.
        let proposal = learn::propose_rule(&rows[seed], category, &rows);
        let affected = match proposal {
            learn::Proposal::Refused(_) => 0,
            learn::Proposal::Accepted(rule, count) => {
                // The count needs no error branch (cycle-2 review decision I2
                // deleted the dead one): it is AT MOST the number of rows
                // `store_transactions::read` parsed — `learn::count_affected`
                // counts entries of that very `Vec`, one per row — a `Vec` cannot
                // hold more than `isize::MAX` elements on a 64-bit target, and
                // `usize` is even narrower on a 32-bit target, so this widening
                // cast from `usize` to `i64` is value-preserving and CANNOT wrap
                // (`analysis_work.rs` uses the same cast for the `total` of a
                // stream: `run.tables.len() as i64`). The branch was also wrong
                // in KIND: it reported `io` AFTER the override was written.
                let number = count as i64;
                match append_learned_rule(&self.data_dir, &learn::rule_to_text(&rule)) {
                    Err(complaint) => {
                        end_with_io(&mut stream, sink, complaint);
                        return interpret::Answered::EndedWith;
                    }
                    Ok(()) => {}
                }
                number
            }
        };
        // (6) The terminal event: the doc's `core-event-result-affected` line.
        let mut payload = Map::<String, Value>::new();
        payload.insert(
            "affected".to_string(),
            Value::Number(serde_json::Number::from(affected)),
        );
        match writer::succeed(&mut stream, sink, &payload) {
            Err(_) => {}
            Ok(_) => {}
        }
        return interpret::Answered::EndedWith;
    }

    /// Drive the WHOLE `add-category` command through its own command stream:
    /// the node `name` goes under `parent` (a `parent:child:grandchild` path,
    /// its LAST segment the immediate parent) by appending one row to
    /// `categories.csv` — never by rewriting it (D28, and `data-files.md`:
    /// "append-only").
    ///
    /// The order of the work is the order of the checks: the text of the file,
    /// the tree built from it, the NAME, the PARENT path, then the append. The
    /// append is decided IN MEMORY first ([store_sidefiles::append_category])
    /// and only a decided append reaches [`fs_atomic::write_atomic`], so every
    /// refusal leaves `categories.csv` byte for byte as it was — the review
    /// focus of this task.
    ///
    /// The refusals are the documented codes of `core-protocol.md` ("Commands",
    /// the `add-category` paragraph): `unknown-category` for a `parent` that is
    /// not a path of the tree, `invalid-parameter` for a name no store column or
    /// tree path can hold (empty, `;`, `:`, the reserved `unknown`, or a name the
    /// tree already holds anywhere — the `DuplicateName` rule of the domain), and
    /// `io` for a store this build could not read or write. Appending the EXACT
    /// row already in the file is NOT a refusal: nothing is written, one `log`
    /// warning says so, and the command answers its `result`.
    fn run_add_category(
        &self,
        verb: &str,
        name: &str,
        parent: Option<String>,
        sink: &mut dyn EventSink,
    ) -> interpret::Answered {
        let mut stream = writer::start(verb.to_string(), ITEMS_OF_A_CATEGORY);
        // (1) The text of `categories.csv`, as TEXT (the store helpers are text
        // in / text out). A file that is NOT there is the empty store; a file
        // that cannot be read at all is a store failure no log can undo.
        let categories_path = self.data_dir.join(CATEGORIES_FILE);
        let text = match read_store_text(&categories_path) {
            Err(complaint) => {
                end_with_io(&mut stream, sink, complaint);
                return interpret::Answered::EndedWith;
            }
            Ok(held) => held,
        };
        // (2) The TREE the `parent` path is checked against, and the complaint
        // of reading it. A missing or unparseable file leaves the EMPTY tree,
        // which names no parent, so a `parent` of a store without categories is
        // refused exactly as `set-category` refuses a category there.
        let (tree, complaints) = analyse_categories::category_tree_at(&self.data_dir);
        for complaint in complaints.iter() {
            log_line(
                &mut stream,
                sink,
                LEVEL_WARN.to_string(),
                complaint.to_string(),
            );
        }
        // (3) The NAME: a name no column of `categories.csv` and no category
        // path can hold. Every text names the OFFENDING part: the empty name,
        // the character that cannot appear in one, and the reserved `unknown`
        // (the label of the analysis bucket of unclassifiable entries, never a
        // node of the tree).
        if name.len() == 0 {
            end_with_reason(
                &mut stream,
                sink,
                ErrorReason::Other("invalid-parameter".to_string()),
                "the name of the new category is empty: the new node needs a name".to_string(),
            );
            return interpret::Answered::EndedWith;
        }
        let mut refused = None;
        for character in name.chars() {
            if character == ';' || character == ':' {
                refused = Some(format!(
                    "the name [{name}] of the new category carries [{character}], which neither a column of {CATEGORIES_FILE} nor a category path can hold"
                ));
                break;
            }
        }
        match &refused {
            None => {}
            Some(complaint) => {
                end_with_reason(
                    &mut stream,
                    sink,
                    ErrorReason::Other("invalid-parameter".to_string()),
                    complaint.to_string(),
                );
                return interpret::Answered::EndedWith;
            }
        }
        if name == UNKNOWN_LABEL {
            end_with_reason(
                &mut stream,
                sink,
                ErrorReason::Other("invalid-parameter".to_string()),
                format!(
                    "the name [{name}] is reserved for the entries the tree cannot place; it is never a node of {CATEGORIES_FILE}"
                ),
            );
            return interpret::Answered::EndedWith;
        }
        // (4) The PARENT path: `category::validate` decides, and its candidate
        // list is what the text names (the same reading `set-category`'s refusal
        // of a category gives). The IMMEDIATE parent is the LAST segment of the
        // path, which is what the `parent` column of one row holds.
        let mut parent_node = String::new();
        match &parent {
            None => {}
            Some(given) => match category::validate(&tree, given) {
                Err(reason) => {
                    end_with_reason(
                        &mut stream,
                        sink,
                        ErrorReason::Other("unknown-category".to_string()),
                        parent_refusal_text(given, &reason),
                    );
                    return interpret::Answered::EndedWith;
                }
                Ok(_) => {
                    let mut segment = String::new();
                    for part in given.split(':') {
                        segment = part.to_string();
                    }
                    parent_node = segment;
                }
            },
        }
        // (5) A NAME the tree already holds ANYWHERE but that is not the exact
        // row about to be appended (the `DuplicateName` rule of
        // `crate::domain::category`: node names are unique across the tree,
        // because the `parent` column addresses a node by name alone). The rows
        // come from the file, so the check is tree-wide; the ONE row it may not
        // refuse is the EXACT row already in the file, because re-asking for
        // that row is the idempotence of the append helper, not a clash — the
        // append answers it with `Skipped` and one `log` warning.
        let (_lines, rows, read_errors) = store_sidefiles::read_categories(&text);
        for failure in read_errors.iter() {
            log_line(
                &mut stream,
                sink,
                LEVEL_WARN.to_string(),
                format!("{CATEGORIES_FILE}: {failure:?}"),
            );
        }
        let entry = store_sidefiles::category(&parent_node, name);
        for row in rows.iter() {
            if row.name() != name {
                continue;
            }
            if *row == entry {
                continue;
            }
            end_with_reason(
                &mut stream,
                sink,
                ErrorReason::Other("invalid-parameter".to_string()),
                format!("category [{name}] already exists"),
            );
            return interpret::Answered::EndedWith;
        }
        // (6) THE APPEND, decided IN MEMORY before a byte is written: the exact
        // row already in the file is `Skipped` (idempotence, the same rule
        // `append_override` holds), and the append's own typed refusal of a
        // field no line can hold is a MALFORMED PARAMETER, never the `io` of a
        // broken disk (cycle-2 review decision I2 of `set-category`, which
        // documents why the CODE of that case is not `io`).
        let (new_text, outcome) = match store_sidefiles::append_category(&text, &entry) {
            Err(codec) => {
                end_with_reason(
                    &mut stream,
                    sink,
                    ErrorReason::Other("invalid-parameter".to_string()),
                    category_parameter_refusal_text(name, &codec),
                );
                return interpret::Answered::EndedWith;
            }
            Ok(pair) => pair,
        };
        if outcome == store_sidefiles::AppendOutcome::Appended {
            match write_store_text(&categories_path, &new_text) {
                Err(complaint) => {
                    end_with_io(&mut stream, sink, complaint);
                    return interpret::Answered::EndedWith;
                }
                Ok(_) => {}
            }
        } else {
            log_line(
                &mut stream,
                sink,
                LEVEL_WARN.to_string(),
                format!(
                    "{CATEGORIES_FILE}: the row [{parent_node};{name}] is already in the file, nothing was appended"
                ),
            );
        }
        // (7) The terminal event: the doc's `core-event-result-add-category`
        // line, naming the node as the `parent:name` path (`name` alone for a
        // root).
        let path_of_the_node = match &parent {
            None => name.to_string(),
            Some(given) => format!("{given}:{name}"),
        };
        let mut payload = Map::<String, Value>::new();
        payload.insert(
            "category".to_string(),
            Value::String(path_of_the_node.to_string()),
        );
        match writer::succeed(&mut stream, sink, &payload) {
            Err(_) => {}
            Ok(_) => {}
        }
        return interpret::Answered::EndedWith;
    }
}

// ---------------------------------------------------------------------------
// The two appends (text in / text out + one atomic write, as import_work.rs)
// ---------------------------------------------------------------------------

/// Append the rendered rule line to `rules/90-learned.txt` unless that exact
/// line is already in the file (decision D10: the rule the SAME correction
/// taught twice is one line, never two). `line` carries no line ending.
///
/// The file is read, the line appended in memory, and the whole text written
/// atomically; the `rules/` directory is created by [`fs_atomic::write_atomic`]
/// itself when the data directory has none.
fn append_learned_rule(data_dir: &Path, line: &str) -> Result<(), String> {
    let path = data_dir.join(RULES_DIR).join(LEARNED_RULES_FILE);
    let existing = match read_store_text(&path) {
        Err(complaint) => {
            return Err(complaint);
        }
        Ok(held) => held,
    };
    if holds_line(&existing, line) {
        return Ok(());
    }
    let mut text = existing;
    if text.len() > 0 && !text.ends_with("\n") {
        text.push_str("\n");
    }
    text.push_str(line);
    text.push_str("\n");
    return write_store_text(&path, &text);
}

/// Whether the text holds EXACTLY `line` as one of its lines — byte-identical,
/// not trimmed, not case-insensitive (decision D10). The line ending is the
/// separator, and a trailing `\r` of a CRLF file is dropped the way every store
/// reader of this core drops it.
fn holds_line(text: &str, line: &str) -> bool {
    for raw in text.split("\n") {
        let held = match raw.strip_suffix("\r") {
            None => raw,
            Some(short) => short,
        };
        if held == line {
            return true;
        }
    }
    return false;
}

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

/// One [`fs_atomic::write_atomic`] of one store text. A failure is the complaint
/// the caller ends its command with.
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

/// The text of one [`fs_atomic::WriteError`] — typed data and no `Display`, like
/// every typed error of this core, so rendering it is the caller's job (the
/// function `import_work.rs` documents for the same variants).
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

/// The text of the ONE `error` event of a `set-category` parameter that
/// [`store_sidefiles::append_override`] cannot keep in `overrides.csv` — typed
/// data with no `Display` again, so rendering it is this module's job (the rule
/// `import_work.rs` documents for the same kind of error). Cycle-2 review
/// decision I2: the CODE of that event is `invalid-parameter`, never `io`, and
/// the text names the offending parameter (`reason`, see the call site).
///
/// Only [`crate::technical::csv::CodecError::NewlineInField`] is REACHABLE from
/// this call site: `append_override` renders exactly three fields through
/// [`crate::technical::csv::render_record`], which hands back that error or
/// [`crate::technical::csv::CodecError::EmptyRecord`] (impossible for three
/// pushed fields) — and none of the errors of the READER path
/// (`UnterminatedQuote`, `StrayQuote`, `NotARecord`). Those arms stay total, not
/// an `unreachable!()`: they answer the same code with the text this module can
/// honestly tell.
fn parameter_refusal_text(reason: &crate::technical::csv::CodecError, id: &str) -> String {
    match reason {
        crate::technical::csv::CodecError::NewlineInField => {
            return format!(
                "the parameter [reason] of the correction of id [{id}] must not contain a line break, which no line of {OVERRIDES_FILE} can hold"
            );
        }
        crate::technical::csv::CodecError::EmptyRecord => {
            return format!(
                "the correction of id [{id}] holds no field that {OVERRIDES_FILE} could hold"
            );
        }
        crate::technical::csv::CodecError::UnterminatedQuote => {
            return format!(
                "a parameter of the correction of id [{id}] names an unbalanced quote no line of {OVERRIDES_FILE} can hold"
            );
        }
        crate::technical::csv::CodecError::StrayQuote => {
            return format!(
                "a parameter of the correction of id [{id}] names a stray quote no line of {OVERRIDES_FILE} can hold"
            );
        }
        crate::technical::csv::CodecError::NotARecord => {
            return format!(
                "a parameter of the correction of id [{id}] is not a record line of {OVERRIDES_FILE}"
            );
        }
    }
}

/// The text of the ONE `error` event of an `add-category` whose `parent` names
/// no path of the tree of `categories.csv`: the same reading
/// [`crate::domain::category::validate`] gives `set-category`'s refusal of a
/// category, so the offending segment and the names that were AVAILABLE at that
/// point are what the user is shown (the candidate list of
/// [`category::PathError::UnknownCategory`], never a guess of this module's).
fn parent_refusal_text(given: &str, reason: &category::PathError) -> String {
    match reason {
        category::PathError::EmptyPath => {
            return format!(
                "the parent [{given}] of the new category is empty, which names no node of the tree of {CATEGORIES_FILE}"
            );
        }
        category::PathError::EmptySegment => {
            return format!(
                "the parent [{given}] of the new category holds an empty segment, which names no node of the tree of {CATEGORIES_FILE}"
            );
        }
        category::PathError::UnknownCategory(segment, candidates) => {
            return format!(
                "the parent [{given}] of the new category is not a node of the tree of {CATEGORIES_FILE}: [{segment}] is unknown (known here: {candidates:?})"
            );
        }
    }
}

/// The text of the ONE `error` event of an `add-category` whose name
/// [`store_sidefiles::append_category`] cannot keep in `categories.csv` — typed
/// data with no `Display`, so rendering it is this module's job (the rule
/// `import_work.rs` documents for the same kind of error). Cycle-2 review
/// decision I2 of `set-category` is the reason the CODE of that case is
/// `invalid-parameter` and never `io`: the refusal happens IN MEMORY, before one
/// byte of the store is touched.
///
/// Only [`crate::technical::csv::CodecError::NewlineInField`] is REACHABLE from
/// this call site — the two columns of one row are rendered by
/// [`crate::technical::csv::render_record`], and the `name` was already refused
/// for carrying a `;` or a `:` above. The other arms stay total, not an
/// `unreachable!()`: they answer the same code with the text this module can
/// honestly tell.
fn category_parameter_refusal_text(
    name: &str,
    reason: &crate::technical::csv::CodecError,
) -> String {
    match reason {
        crate::technical::csv::CodecError::NewlineInField => {
            return format!(
                "the name [{name}] of the new category must not contain a line break, which no line of {CATEGORIES_FILE} can hold"
            );
        }
        crate::technical::csv::CodecError::EmptyRecord => {
            return format!(
                "the new category [{name}] holds no field that {CATEGORIES_FILE} could hold"
            );
        }
        crate::technical::csv::CodecError::UnterminatedQuote => {
            return format!(
                "the name [{name}] of the new category names an unbalanced quote no line of {CATEGORIES_FILE} can hold"
            );
        }
        crate::technical::csv::CodecError::StrayQuote => {
            return format!(
                "the name [{name}] of the new category names a stray quote no line of {CATEGORIES_FILE} can hold"
            );
        }
        crate::technical::csv::CodecError::NotARecord => {
            return format!(
                "the name [{name}] of the new category is not a record line of {CATEGORIES_FILE}"
            );
        }
    }
}

/// One `log` event of the running command; a refusal of the stream (already
/// ended, or a cancel seen) is not a second failure this command could report
/// anywhere (the same treatment `analysis_work.rs` and `import_work.rs` give).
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
/// `import_work.rs` makes for the same case).
fn end_with_io(stream: &mut writer::CommandStream, sink: &mut dyn EventSink, complaint: String) {
    end_with_reason(stream, sink, ErrorReason::Io, complaint);
}

// ============================================================================
// Tests
// ============================================================================

/// The trait the tests call [`RefineWork::do_command`] through.
#[cfg(test)]
use super::interpret::Work;

// The types the tests name (the production half of the module imports what it
// needs above).
#[cfg(test)]
use crate::domain::classify;
#[cfg(test)]
use crate::domain::transaction;
#[cfg(test)]
use crate::domain::transaction::Transaction;
#[cfg(test)]
use crate::technical::view;

/// The SCRATCH PARENT of this module, MODULE-PRIVATE like every other store and
/// transport module's, so no test's cleanup can delete another module's scratch
/// tree. NOTE (recorded as a finding for the hygiene gate): the root-level gate
/// `find . -maxdepth 1 -name 'test-scratch*'` cannot see this directory, which
/// lives below `core/`; the deeper `find . -name 'test-scratch*'` is what
/// checks a core-package unit-test scratch tree.
#[cfg(test)]
const SCRATCH_PARENT: &str = "test-scratch-refine-work";

/// The scratch ROOT of one test PROCESS: `test-scratch-refine-work/p<process
/// id>`. The module-private parent alone is NOT collision-proof: two
/// concurrent `cargo test` runs of this workspace (GitHub issue #11) share
/// even the parent, so the per-process segment below it — the pattern of
/// `fs_atomic.rs` — is what keeps two runs from colliding on one test's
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
        "cannot create the refine work test scratch directory after {SCRATCH_CREATE_ATTEMPTS} attempts: {}",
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
                panic!("cannot create a refine-work fixture directory: {reason}");
            }
            Ok(_) => {}
        },
    }
    match std::fs::write(&path, text) {
        Err(reason) => {
            panic!("cannot write a refine-work fixture: {reason}");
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

/// Whether `path` exists at all.
#[cfg(test)]
fn exists(path: &std::path::PathBuf) -> bool {
    match std::fs::metadata(path) {
        Err(_) => {
            return false;
        }
        Ok(_) => {
            return true;
        }
    }
}

/// The `categories.csv` of the fixture, in the wire format
/// `store_sidefiles::read_categories` reads (`parent;name`): the root
/// `general` and its child `dining`.
#[cfg(test)]
const FIXTURE_CATEGORIES_TEXT: &str = "# refine-work categories\n;general\ngeneral;dining\n";

/// The three `SUPERMARKET NORTHS` rows sharing the 2-token prefix
/// `SUPERMARKET NORTHS` (so `learn` proposes `SUPERMARKET NORTHS`, which covers
/// all three) plus one unrelated row. Built through
/// [`store_transactions::append`] of `from_stored` values, exactly the way the
/// import path builds the store.
#[cfg(test)]
fn fixture_transactions_text() -> String {
    let mut text = String::new();
    for holder in [
        "SUPERMARKET NORTHS 01",
        "SUPERMARKET NORTHS 02",
        "SUPERMARKET NORTHS 03",
    ]
    .iter()
    {
        let row = match transaction::from_stored(
            "unused",
            "2024-01-03",
            -100,
            "EUR",
            holder,
            "MART",
            "test",
        ) {
            Err(reason) => {
                panic!("the refine-work fixture row is rejected: {reason:?}");
            }
            Ok(held) => held,
        };
        match store_transactions::append(&text, &row) {
            Err(reason) => {
                panic!("the refine-work fixture row cannot be appended: {reason:?}");
            }
            Ok(pair) => {
                text = pair.0;
            }
        }
    }
    let unrelated = match transaction::from_stored(
        "unused",
        "2024-01-04",
        -200,
        "EUR",
        "BOOKS ONLINE",
        "THONIX",
        "test",
    ) {
        Err(reason) => {
            panic!("the refine-work fixture row is rejected: {reason:?}");
        }
        Ok(held) => held,
    };
    match store_transactions::append(&text, &unrelated) {
        Err(reason) => {
            panic!("the refine-work fixture row cannot be appended: {reason:?}");
        }
        Ok(pair) => {
            text = pair.0;
        }
    }
    return text;
}

/// The fixture data directory: `categories.csv`, `transactions.csv`, and NO
/// `overrides.csv` and NO `rules/` directory — the store a fresh daemon leaves.
/// The rows of `transactions.csv` are read back through the store's own reader.
#[cfg(test)]
fn fixture_store(name: String) -> (std::path::PathBuf, Vec<Transaction>) {
    let store = scratch(name);
    write_file(&store, "categories.csv", FIXTURE_CATEGORIES_TEXT);
    let text = fixture_transactions_text();
    write_file(&store, "transactions.csv", &text);
    let (rows, errors) = store_transactions::read(&text);
    assert!(errors.len() == 0);
    assert!(rows.len() == 4);
    return (store, rows);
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
                    "the frame [{frame}] of the refine work does not read back as one event of the protocol",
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

/// The `affected` of the ONE `result` event, `-1` when there is none.
#[cfg(test)]
fn affected_of(events: &Vec<proto::event::Event>) -> i64 {
    for event in events.iter() {
        match event {
            proto::event::Event::Result(_, payload) => match payload.get("affected") {
                None => {
                    return -1;
                }
                Some(held) => match held.as_i64() {
                    None => {
                        return -1;
                    }
                    Some(number) => {
                        return number;
                    }
                },
            },
            _ => {}
        }
    }
    return -1;
}

/// Run ONE `set-category` through the production chain
/// (`RefineWork::new(store, AnalysisWork::new(store))`) and return the decoded
/// events.
#[cfg(test)]
fn drive(
    store: &std::path::PathBuf,
    id: String,
    category: String,
    reason: String,
) -> Vec<proto::event::Event> {
    let mut work = RefineWork::new(store.to_path_buf(), AnalysisWork::new(store.to_path_buf()));
    let mut out = collecting();
    let answered = work.do_command(Command::SetCategory(id, category, reason), &mut out);
    assert!(answered == interpret::Answered::EndedWith);
    return events_of(&out.frames);
}

/// The rows of `data_dir`/overrides.csv, and the orphans and read failures.
#[cfg(test)]
fn override_rows(
    store: &std::path::PathBuf,
) -> (
    Vec<classify::Override>,
    Vec<classify::Override>,
    Vec<store_sidefiles::ReadError>,
) {
    let mut known = Vec::<String>::new();
    let (rows, _) = store_transactions::read(&read_text(&store.join("transactions.csv")));
    for row in rows.iter() {
        known.push(row.id.to_string());
    }
    return store_sidefiles::read_overrides(&read_text(&store.join("overrides.csv")), &known);
}

/// The category of one id in the read view of `store`, `None` when no entry
/// carries it.
#[cfg(test)]
fn category_in_view(store: &std::path::PathBuf, id: &str) -> Option<String> {
    let view = view::read_view(store);
    for entry in view.entries.iter() {
        if entry.transaction.id == id {
            match &entry.category {
                classify::Classification::Category(path) => {
                    return Some(path.to_string());
                }
                classify::Classification::Unknown => {
                    return None;
                }
            }
        }
    }
    return None;
}

#[test]
fn a_correction_stores_an_override_and_learns_a_rule() {
    // R004 in one command: the override row AND the learned rule land, and the
    // result names the transactions the rule now covers (the 3 SUPERMARKET
    // NORTHS rows; the `learn` affected count includes the seed).
    let (store, rows) =
        fixture_store("a_correction_stores_an_override_and_learns_a_rule".to_string());
    let seed = rows[0].id.to_string();
    let events = drive(
        &store,
        seed.to_string(),
        "general:dining".to_string(),
        "user".to_string(),
    );
    assert!(kinds_of(&events) == ["result".to_string()].to_vec());
    assert!(affected_of(&events) == 3);
    // overrides.csv: exactly one row, the pinned triple.
    let (rows, orphans, errors) = override_rows(&store);
    assert!(errors.len() == 0 && orphans.len() == 0);
    assert!(rows.len() == 1);
    assert!(
        rows[0]
            == classify::Override {
                id: seed.to_string(),
                category: "general:dining".to_string(),
                reason: "user".to_string()
            }
    );
    // rules/90-learned.txt: exists, parses, exactly one line, and that line is
    // the canonical proposal `learn` renders.
    let learned_path = store.join("rules").join("90-learned.txt");
    assert!(exists(&learned_path));
    let text = read_text(&learned_path);
    let parsed = match crate::domain::rule::parse_rules(&text) {
        Err(reason) => {
            panic!("the learned rule file does not parse: {reason:?}");
        }
        Ok(held) => held,
    };
    assert!(parsed.len() == 1);
    assert!(parsed[0].category == "general:dining".to_string());
    assert!(parsed[0].pattern == "SUPERMARKET NORTHS".to_string());
    assert!(text.split("\n").filter(|line| line.len() > 0).count() == 1);
    scratch_release(&store);
}

#[test]
fn the_learned_rule_reapplies_on_next_read_and_transactions_csv_stays_byte_identical() {
    // `architecture.md`, "Classification is Derived, never Stored": nothing
    // stores a category — the store gains a RULE,
    // never a category column, and the transactions keep their bytes.
    let (store, rows) = fixture_store(
        "the_learned_rule_reapplies_on_next_read_and_transactions_csv_stays_byte_identical"
            .to_string(),
    );
    let before = read_text(&store.join("transactions.csv"));
    let seed = rows[0].id.to_string();
    let events = drive(
        &store,
        seed.to_string(),
        "general:dining".to_string(),
        "user".to_string(),
    );
    assert!(affected_of(&events) == 3);
    // The seed is fixed by the override, the other two by the rule; all three
    // read back as `general:dining`, and the unrelated row is untouched.
    for index in 0..3 {
        match category_in_view(&store, &rows[index].id) {
            None => {
                panic!("row {} lost its category in the view", rows[index].id);
            }
            Some(held) => {
                assert!(held == "general:dining".to_string());
            }
        }
    }
    match category_in_view(&store, &rows[3].id) {
        None => {}
        Some(held) => {
            panic!("the unrelated row gained a category {held}");
        }
    }
    assert!(read_text(&store.join("transactions.csv")) == before);
    scratch_release(&store);
}

#[test]
fn override_beats_learned_rule() {
    // The second correction for the SAME id: its category wins on read, even
    // though the first learned rule still matches that transaction.
    let (store, rows) = fixture_store("override_beats_learned_rule".to_string());
    let seed = rows[0].id.to_string();
    let events = drive(
        &store,
        seed.to_string(),
        "general:dining".to_string(),
        "user".to_string(),
    );
    assert!(affected_of(&events) == 3);
    let events = drive(
        &store,
        seed.to_string(),
        "general".to_string(),
        "user".to_string(),
    );
    assert!(kinds_of(&events) == ["result".to_string()].to_vec());
    assert!(affected_of(&events) == 3);
    // Both override rows survive (append-only), and the LAST one wins.
    let (rows, orphans, errors) = override_rows(&store);
    assert!(errors.len() == 0 && orphans.len() == 0);
    assert!(rows.len() == 2);
    assert!(
        rows[1]
            == classify::Override {
                id: seed.to_string(),
                category: "general".to_string(),
                reason: "user".to_string()
            }
    );
    match category_in_view(&store, &seed) {
        None => {
            panic!("the seed lost its category");
        }
        Some(held) => {
            assert!(held == "general".to_string());
        }
    }
    scratch_release(&store);
}

#[test]
fn refused_learning_still_stores_the_override() {
    // A unique description gives `learn` nothing to generalize. The correction
    // still worked, so the answer is a `result` with `affected` 0 and the
    // override on file — and no rule file appears at all.
    let (store, rows) = fixture_store("refused_learning_still_stores_the_override".to_string());
    let unrelated = rows[3].id.to_string();
    let events = drive(
        &store,
        unrelated.to_string(),
        "general".to_string(),
        "user".to_string(),
    );
    assert!(kinds_of(&events) == ["result".to_string()].to_vec());
    assert!(affected_of(&events) == 0);
    assert!(exists(&store.join("rules").join("90-learned.txt")) == false);
    let (rows, orphans, errors) = override_rows(&store);
    assert!(errors.len() == 0 && orphans.len() == 0 && rows.len() == 1);
    assert!(
        rows[0]
            == classify::Override {
                id: unrelated.to_string(),
                category: "general".to_string(),
                reason: "user".to_string()
            }
    );
    match category_in_view(&store, &unrelated) {
        None => {
            panic!("the override did not classify the row");
        }
        Some(held) => {
            assert!(held == "general".to_string());
        }
    }
    scratch_release(&store);
}

/// A snapshot of every file below `dir` as `(relative path, text)` pairs, plus
/// the byte-comparable listing of what the command must not change.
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
fn unknown_transaction_id_is_reported_and_nothing_is_written() {
    // Decision D6: the pinned code, and BEFORE/AFTER byte snapshots of the whole
    // data directory show no new and no changed file.
    let (store, rows) =
        fixture_store("unknown_transaction_id_is_reported_and_nothing_is_written".to_string());
    let before = snapshot(&store);
    let events = drive(
        &store,
        "0000000000".to_string(),
        "general:dining".to_string(),
        "user".to_string(),
    );
    assert!(kinds_of(&events) == ["error".to_string()].to_vec());
    assert!(code_of(&events) == "unknown-transaction".to_string());
    assert!(error_text_of(&events).contains("0000000000"));
    assert!(affected_of(&events) == -1);
    let _ = rows;
    assert!(snapshot(&store) == before);
    assert!(exists(&store.join("overrides.csv")) == false);
    assert!(exists(&store.join("rules")) == false);
    scratch_release(&store);
}

#[test]
fn unknown_category_is_reported_and_nothing_is_written() {
    // The other half of D6. The category is checked against the tree of
    // `categories.csv`, so `general` (a root) is fine and `general:cinema` is
    // not — and the transaction id is found FIRST, which is why the id naming
    // in the text of THIS error still names the category, not the id.
    let (store, rows) =
        fixture_store("unknown_category_is_reported_and_nothing_is_written".to_string());
    let seed = rows[0].id.to_string();
    let before = snapshot(&store);
    let events = drive(
        &store,
        seed.to_string(),
        "general:cinema".to_string(),
        "user".to_string(),
    );
    assert!(kinds_of(&events) == ["error".to_string()].to_vec());
    assert!(code_of(&events) == "unknown-category".to_string());
    assert!(error_text_of(&events).contains("general:cinema"));
    assert!(snapshot(&store) == before);
    assert!(exists(&store.join("overrides.csv")) == false);
    assert!(exists(&store.join("rules")) == false);
    scratch_release(&store);
}

#[test]
fn line_break_in_the_reason_refuses_and_writes_nothing() {
    // Cycle-2 review decision I2: the one reachable typed refusal of
    // `store_sidefiles::append_override` is a MALFORMED PARAMETER (`reason` with
    // a line break, which the wire can hand and the CLI never sends), reported as
    // `other("invalid-parameter")` and NOT as `io` — and the whole data directory
    // keeps its bytes, because the append fails in memory before any write. The
    // reviewer reproduced it through the real pipe binary with a `reason` of
    // "a-CR-b" (and the same with a line feed), which used to answer the `io`
    // code. `reason` is the only free-form parameter of the verb: `id` matched a
    // row of `transactions.csv` and `category` a node of the tree, and neither
    // store format expresses a line break.
    let (store, rows) =
        fixture_store("line_break_in_the_reason_refuses_and_writes_nothing".to_string());
    let seed = rows[0].id.to_string();
    let transactions_before = read_text(&store.join("transactions.csv"));
    let before = snapshot(&store);
    // `char::from` so no escape of the test source is needed.
    for break_char in [char::from(10), char::from(13)].iter() {
        let reason = format!("a{break_char}b");
        let events = drive(
            &store,
            seed.to_string(),
            "general:dining".to_string(),
            reason.to_string(),
        );
        assert!(kinds_of(&events) == ["error".to_string()].to_vec());
        assert!(code_of(&events) == "invalid-parameter".to_string());
        // The text names the offending parameter and says what is wrong with it.
        assert!(error_text_of(&events).contains("reason"));
        assert!(error_text_of(&events).contains("line break"));
        assert!(affected_of(&events) == -1);
    }
    // NOTHING was written: every file below the data directory is byte-for-byte
    // what it was, no `overrides.csv` and no `rules/` appeared, and
    // `transactions.csv` in particular kept its bytes.
    assert!(snapshot(&store) == before);
    assert!(exists(&store.join("overrides.csv")) == false);
    assert!(exists(&store.join("rules")) == false);
    assert!(read_text(&store.join("transactions.csv")) == transactions_before);
    scratch_release(&store);
}

#[test]
fn second_identical_set_category_is_idempotent() {
    // Decision D10 plus `append_override`'s "fully identical record" skip: the
    // SECOND identical call changes no byte of either file and reports the same
    // `affected`.
    let (store, rows) = fixture_store("second_identical_set_category_is_idempotent".to_string());
    let seed = rows[0].id.to_string();
    let first = drive(
        &store,
        seed.to_string(),
        "general:dining".to_string(),
        "user".to_string(),
    );
    let overrides_first = read_text(&store.join("overrides.csv"));
    let learned_first = read_text(&store.join("rules").join("90-learned.txt"));
    let second = drive(
        &store,
        seed.to_string(),
        "general:dining".to_string(),
        "user".to_string(),
    );
    assert!(affected_of(&first) == affected_of(&second));
    assert!(affected_of(&second) == 3);
    assert!(read_text(&store.join("overrides.csv")) == overrides_first);
    assert!(read_text(&store.join("rules").join("90-learned.txt")) == learned_first);
    let (rows, _, errors) = override_rows(&store);
    assert!(errors.len() == 0 && rows.len() == 1);
    assert!(
        read_text(&store.join("rules").join("90-learned.txt"))
            .split("\n")
            .filter(|line| line.len() > 0)
            .count()
            == 1
    );
    scratch_release(&store);
}

#[test]
fn corrupt_transaction_lines_are_logged_and_the_command_carries_on() {
    // The store stays readable to the last row that parses: a broken line is a
    // `warn` log event of the running command, never a failure of the command.
    let (store, rows) = fixture_store(
        "corrupt_transaction_lines_are_logged_and_the_command_carries_on".to_string(),
    );
    let text = read_text(&store.join("transactions.csv"));
    let broken = format!("{text}this line has too few columns\n");
    write_file(&store, "transactions.csv", &broken);
    let seed = rows[0].id.to_string();
    let events = drive(
        &store,
        seed.to_string(),
        "general:dining".to_string(),
        "user".to_string(),
    );
    assert!(levels_of(&events) == ["warn".to_string()].to_vec());
    assert!(kinds_of(&events) == ["log".to_string(), "result".to_string()].to_vec());
    assert!(affected_of(&events) == 3);
    scratch_release(&store);
}

#[test]
fn a_store_without_categories_or_transactions_refuses_the_id_first() {
    // An empty data directory names no transaction, so the `unknown-transaction`
    // code answers before the empty category tree is ever reached — and nothing
    // is created.
    let store =
        scratch("a_store_without_categories_or_transactions_refuses_the_id_first".to_string());
    let before = snapshot(&store);
    let events = drive(
        &store,
        "3f9a1c7e".to_string(),
        "general:dining".to_string(),
        "user".to_string(),
    );
    assert!(kinds_of(&events) == ["error".to_string()].to_vec());
    assert!(code_of(&events) == "unknown-transaction".to_string());
    assert!(snapshot(&store) == before);
    scratch_release(&store);
}

#[test]
fn every_other_verb_falls_through_to_the_untouched_chain() {
    // Decision D5: the wrapper changes NOTHING about the verbs it does not own.
    // `list-pending` is still refused by `interpret::WiredNowhere` with the
    // `io` code naming plan item 6.3 (the refusal table D7 pins).
    let (store, _) =
        fixture_store("every_other_verb_falls_through_to_the_untouched_chain".to_string());
    let mut work = RefineWork::new(store.to_path_buf(), AnalysisWork::new(store.to_path_buf()));
    let mut out = collecting();
    let answered = work.do_command(Command::ListPending, &mut out);
    // `WiredNowhere` refuses it on the interpreter's `AnswerWith` route, which
    // writes no frame of its own — the code and the text are the pinned ones.
    match answered {
        interpret::Answered::AnswerWith(reason, text) => {
            assert!(proto::event::reason_name(&reason) == "io".to_string());
            assert!(text.contains("plan item 6.3"));
        }
        interpret::Answered::EndedWith => {
            panic!("list-pending was answered by a stream this build never opened");
        }
    }
    assert!(out.frames.len() == 0);
    // `set-category` is NO LONGER refused by that fallback: the store of the
    // SAME chain is what answers it now (tested above), and D7 pins that the
    // refusal table of `WiredNowhere` itself stays untouched.
    let refused = work.do_command(
        Command::ConfirmAnnotation("a1b2c3".to_string(), proto::command::ConfirmTarget::Reject),
        &mut out,
    );
    match refused {
        interpret::Answered::AnswerWith(reason, _) => {
            assert!(proto::event::reason_name(&reason) == "io".to_string());
        }
        interpret::Answered::EndedWith => {
            panic!("confirm-annotation is wired by a later task, and this test names 6.3");
        }
    }
    scratch_release(&store);
}
// ---------------------------------------------------------------------------
// The `add-category` verb (the append half of the prompt flow, issue #16)
// ---------------------------------------------------------------------------

/// Run ONE `add-category` through the production chain and return the decoded
/// events (the `drive` shape of `set-category`'s tests).
#[cfg(test)]
fn drive_add_category(
    store: &std::path::PathBuf,
    name: String,
    parent: Option<String>,
) -> Vec<proto::event::Event> {
    let mut work = RefineWork::new(store.to_path_buf(), AnalysisWork::new(store.to_path_buf()));
    let mut out = collecting();
    let answered = work.do_command(Command::AddCategory(name, parent), &mut out);
    assert!(answered == interpret::Answered::EndedWith);
    return events_of(&out.frames);
}

/// The `category` key of the ONE `result` event, empty when there is none (the
/// `affected_of` pattern of this module).
#[cfg(test)]
fn appended_category_of(events: &Vec<proto::event::Event>) -> String {
    for event in events.iter() {
        match event {
            proto::event::Event::Result(_, payload) => match payload.get("category") {
                None => {
                    return String::new();
                }
                Some(held) => match held.as_str() {
                    None => {
                        return String::new();
                    }
                    Some(one) => {
                        return one.to_string();
                    }
                },
            },
            _ => {}
        }
    }
    return String::new();
}

#[test]
fn add_category_appends_under_the_parent_and_keeps_the_old_bytes() {
    // The row lands in the file as `parent-name;name` (the IMMEDIATE parent's
    // name, never the path), the bytes already in the file are an untouched
    // prefix (D28, append-only), the payload names the node as a path, and the
    // tree the NEXT read builds already names it — which is what lets
    // `set-category` use the new node at once.
    let (store, _) = fixture_store("add_category_appends_a_row".to_string());
    let before = read_text(&store.join("categories.csv"));
    let events = drive_add_category(
        &store,
        "cinema".to_string(),
        Some("general:dining".to_string()),
    );
    assert!(kinds_of(&events) == ["result".to_string()].to_vec());
    assert!(appended_category_of(&events) == "general:dining:cinema".to_string());
    let after = read_text(&store.join("categories.csv"));
    assert!(after.starts_with(&before));
    assert!(after.ends_with("dining;cinema\n"));
    // The tree reload path: the new node is a node of the tree now.
    let (tree, complaints) = analyse_categories::category_tree_at(&store);
    assert!(complaints.len() == 0);
    assert!(category::is_valid(&tree, "general:dining:cinema"));
    scratch_release(&store);
}

#[test]
fn add_category_without_a_parent_appends_a_root_row() {
    // The no-parent form: the row is `;name`, and the payload names the node by
    // its name alone, because a root is a path of one segment.
    let (store, _) = fixture_store("add_category_appends_a_root".to_string());
    let before = read_text(&store.join("categories.csv"));
    let events = drive_add_category(&store, "errands".to_string(), None);
    assert!(kinds_of(&events) == ["result".to_string()].to_vec());
    assert!(appended_category_of(&events) == "errands".to_string());
    let after = read_text(&store.join("categories.csv"));
    assert!(after.starts_with(&before));
    assert!(after.ends_with(";errands\n"));
    let (tree, _) = analyse_categories::category_tree_at(&store);
    assert!(category::is_valid(&tree, "errands"));
    scratch_release(&store);
}

#[test]
fn add_category_of_an_exact_row_twice_warns_and_still_succeeds() {
    // The idempotence of the append helper: the EXACT row already in the file
    // writes nothing, ONE warn log says so, and the command answers its result
    // exactly as the first call did.
    let (store, _) = fixture_store("add_category_exact_row_twice".to_string());
    let first = drive_add_category(
        &store,
        "cinema".to_string(),
        Some("general:dining".to_string()),
    );
    assert!(kinds_of(&first) == ["result".to_string()].to_vec());
    let written = read_text(&store.join("categories.csv"));
    let second = drive_add_category(
        &store,
        "cinema".to_string(),
        Some("general:dining".to_string()),
    );
    // `log` is the EVENT kind; the LEVEL of that one log is `warn` (the level
    // every store complaint of this core carries).
    assert!(kinds_of(&second) == ["log".to_string(), "result".to_string()].to_vec());
    assert!(levels_of(&second) == ["warn".to_string()].to_vec());
    assert!(appended_category_of(&second) == "general:dining:cinema".to_string());
    assert!(read_text(&store.join("categories.csv")) == written);
    scratch_release(&store);
}

#[test]
fn add_category_refusals_name_what_is_wrong_and_write_nothing() {
    // Every refusal of the `add-category` row and its documented code: an
    // `unknown-category` for a parent the tree does not name (with the
    // candidates of the domain's own validation), an `invalid-parameter` for a
    // name no column or path can hold (empty, `;`, `:`, the reserved `unknown`)
    // or for a name the tree already holds ANYWHERE. Every one leaves the whole
    // data directory byte for byte as it was — the review focus of the task.
    let cases: Vec<(String, Option<String>, String, Vec<String>)> = vec![
        (
            "cinema".to_string(),
            Some("general; dining".to_string()),
            "unknown-category".to_string(),
            vec!["general; dining".to_string()],
        ),
        (
            "cinema".to_string(),
            Some("nosuchparent".to_string()),
            "unknown-category".to_string(),
            vec!["nosuchparent".to_string(), "general".to_string()],
        ),
        (
            "x:y".to_string(),
            None,
            "invalid-parameter".to_string(),
            vec!["x:y".to_string(), ":".to_string()],
        ),
        (
            "bad;name".to_string(),
            None,
            "invalid-parameter".to_string(),
            vec!["bad;name".to_string(), ";".to_string()],
        ),
        (
            "".to_string(),
            None,
            "invalid-parameter".to_string(),
            vec!["empty".to_string()],
        ),
        (
            "unknown".to_string(),
            None,
            "invalid-parameter".to_string(),
            vec!["unknown".to_string(), "reserved".to_string()],
        ),
        (
            "dining".to_string(),
            None,
            "invalid-parameter".to_string(),
            vec!["category [dining] already exists".to_string()],
        ),
    ];
    for case in cases.into_iter() {
        let (name, parent, code, needles) = case;
        let label = format!("{name} / {parent:?}");
        let (store, _) = fixture_store(format!("add_category_refusal_{code}").to_string());
        let before = snapshot(&store);
        let events = drive_add_category(&store, name.to_string(), parent);
        assert!(
            kinds_of(&events) == ["error".to_string()].to_vec(),
            "{label}"
        );
        assert!(code_of(&events) == code.to_string(), "{label}");
        assert!(appended_category_of(&events) == String::new(), "{label}");
        for needle in needles.iter() {
            assert!(
                error_text_of(&events).contains(needle),
                "the refusal text of {label} [{}] does not name [{needle}]",
                error_text_of(&events)
            );
        }
        assert!(snapshot(&store) == before, "{label} wrote to the store");
        scratch_release(&store);
    }
}

#[test]
fn add_category_of_a_store_without_categories_appends_the_first_row() {
    // The store a fresh daemon never leaves (T2 seeds the starter tree, so this
    // is the seeding-failure path): with no `categories.csv` at all and no
    // parent asked for, the new root is the one row of the file — and no
    // complaint is a failure. A PARENT, on the other hand, is refused: the
    // empty tree names no node.
    let store = scratch("add_category_without_categories_store".to_string());
    let events = drive_add_category(&store, "errands".to_string(), None);
    // The empty tree the missing file leaves is ONE `log` warning (the treatment
    // `category_tree_at` gives every store with no `categories.csv`), and the
    // command still answers its result.
    assert!(kinds_of(&events) == ["log".to_string(), "result".to_string()].to_vec());
    assert!(read_text(&store.join("categories.csv")).starts_with(";errands\n"));
    scratch_release(&store);

    let store = scratch("add_category_without_categories_parent".to_string());
    let events = drive_add_category(&store, "cinema".to_string(), Some("general".to_string()));
    // The missing file is ONE `log` warning of the empty tree it leaves, and the
    // empty tree names no parent — so the refusal is `unknown-category`.
    assert!(kinds_of(&events) == ["log".to_string(), "error".to_string()].to_vec());
    assert!(code_of(&events) == "unknown-category".to_string());
    scratch_release(&store);
}
