//! The screen model of the GUI — plan item 6.5, the half of the model/view
//! split that is tested HEADLESS: no window, no toolkit, no I/O of any kind.
//!
//! [`UiModel`] is the structured state the window shows,
//! [`UiModel::apply_event`] the one way it grows: every event the daemon sent
//! is rendered by [`cli::render::render_event`] (D4 — the GUI does NOT
//! re-implement the line renderer) AND folded into the structured fields the
//! view reads: a `progress` frame keeps its raw tuple in [`UiModel::progress`]
//! while its line stays OUT of the log (the D2-A trim); a `list-pending`
//! result's `pending` entries give their
//! `annotation` ids in order (`doc/architecture/core-protocol.md`, the
//! `list-pending` result is
//! exactly "the fields a UI needs"), a `set-category` result's `affected` is
//! the number of transactions the learned rule now covers, and an `analyze`
//! result's `tables` are kept as they arrived on the wire
//! ([`serde_json::Value`], shown by the view as plain rows — for tables
//! whose wire shape matches a known analysis the view additionally draws a
//! graph beside them, the graph type shown being session-only UI state in
//! [`Inputs`]), and a `list-analyses` result's `analyses` entries name the
//! drop-down choices the analyze row picks from.
//!
//! [`Inputs`] is the raw widget state of one frame — the text fields and the buttons the user touched — and [`UiModel::dispatch_requests`] is the ONLY reading of it: it turns a frame's state into the D1 verbs to run, each with the reason `doc/architecture/core-protocol.md` fixes for a UI command ([`REASON_USER`]).
//! A requested button whose fields are empty is no command at all: nothing partial is ever sent.
//!
//! The rules this module cannot break, and the reviewer should look for them:
//!
//! * no window toolkit of any kind, and no I/O (the headless gate of
//!   plan.md:300, pinned by the source-grep test in
//!   the headless suite of `tests/model_headless.rs`);
//! * no financial logic and no protocol re-implementation (D4,
//!   `architecture.md`, "White Box User Interface"): the module knows only
//!   [`proto::event::Event`] and [`proto::command::Command`] values and the
//!   shared `cli` renderer, exactly like the `tui` model.

use nucleo::Matcher;
use nucleo::Utf32Str;
use nucleo::pattern::CaseMatching;
use nucleo::pattern::Normalization;
use nucleo::pattern::Pattern;
use proto::command::Command;
use proto::command::ConfirmTarget;
use proto::event::Event;
use serde_json::Value;

/// The `reason` every `set-category` command from this window carries (D1):
/// the user is typing into the fields the buttons read, so the reason the
/// protocol asks for is exactly `"user"`.
const REASON_USER: &str = "user";

/// The two `source` kinds the daemon's `list-analyses` answer uses (the
/// `analyses` entries of the doc example `core-event-result-list-analyses`),
/// spelled exactly as on the wire. An entry naming any other source is
/// skipped (forward compatibility with later daemons).
const SOURCE_BUILTIN: &str = "builtin";
const SOURCE_PLUGIN: &str = "plugin";

/// One analysis name the daemon accepts: an entry of the `analyses` array of
/// a `list-analyses` result, its `name` and its `source` exactly as the wire
/// delivered them.
#[derive(Debug, Clone, PartialEq)]
pub struct AnalysisChoice {
    /// The analysis name, as an `analyze` command would name it.
    pub name: String,
    /// Where the name comes from: [`SOURCE_BUILTIN`] or [`SOURCE_PLUGIN`].
    pub source: String,
}

/// One entry of the `browse` popup's listing: the name of a directory entry
/// as the `browse` module named it, the full path to show on picking it, and
/// whether it is a directory (a symlink counts as a file).
/// Built by `crate::browser`, never by anything in this module.
#[derive(Debug, Clone, PartialEq)]
pub struct BrowseEntry {
    /// The entry's name, the last component of its path.
    pub name: String,
    /// The entry's full path, absolute (the machine-local fact filling
    /// `inputs.import_path` on a pick).
    pub path: String,
    /// Whether the entry names a directory.
    pub is_dir: bool,
}

/// One entry of the `assign` window's entry list: a row of the daemon's `unclassified` table (the doc section of `core-protocol` for `list-unclassified`), its cells exactly as the wire delivered them — the `date` as the canonical string, the `amount` as the integer the `money` column carries (`analysis_host::json_of_table` emits integers, never re-scaled).
/// Built by [`UiModel::apply_event`], never by anything else.
#[derive(Debug, Clone, PartialEq)]
pub struct UnclassifiedRow {
    /// The transaction id, the key the `set-category` command needs.
    pub id: String,
    /// The date, as the `date` string the wire carried.
    pub date: String,
    /// The amount, the integer the `money` cell held.
    pub amount: i64,
    /// The currency code.
    pub currency: String,
    /// The description.
    pub description: String,
    /// The counterparty.
    pub counterparty: String,
}

/// One node of the `assign` window's category list: a row of the daemon's
/// `categories` table (the doc section of `core-protocol` for
/// `list-categories`), `parent` empty for a root node.
#[derive(Debug, Clone, PartialEq)]
pub struct CategoryRow {
    /// The parent path, empty for a root node.
    pub parent: String,
    /// The node's own name.
    pub name: String,
}

impl CategoryRow {
    /// The `parent:name` display path a root node spells by its bare name
    /// (`name` alone when `parent` is empty, exactly as the daemon names a
    /// node in an `add-category` answer).
    pub fn display_path(&self) -> String {
        if self.parent.len() == 0 {
            return self.name.to_string();
        }
        return format!("{}:{}", self.parent, self.name);
    }
}

/// The frame state of the `assign categories` window (D20): whether it is open, the entries the last two refreshes listed, the categories likewise, and the picked entry (`None` when none is picked, dropped by every refresh whose new list no longer holds the picked entry — the stale-rule of the plan's edge cases).
/// The window's data is filled by [`UiModel::apply_event`] (the `tables` payloads of the two listings) and its markers by [`Inputs`]; nothing here is toolkit state.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct AssignState {
    /// Whether the window is showing (the X button and the model's close
    /// marker leave it false WITHOUT clearing the listed data).
    pub open: bool,
    /// The entries of the LAST `unclassified` listing, in the daemon's order.
    pub entries: Vec<UnclassifiedRow>,
    /// The categories of the LAST `categories` listing, in file order.
    pub categories: Vec<CategoryRow>,
    /// The index of the picked entry into `entries`, `None` when none is.
    pub picked: Option<usize>,
}

/// The rows of an `unclassified` table object: every row of six cells with the pinned types (`text`, `date` string, integer `money`, three `text`) becomes one [`UnclassifiedRow`]; a row of any other shape is skipped, not guessed at (the forward-compatibility rule of the other payload folds).
/// A header-only table (no rows at all — the year that holds none) yields an empty list, the window's "nothing unclassified" line.
fn unclassified_rows(table: &Value) -> Vec<UnclassifiedRow> {
    let mut rows = Vec::<UnclassifiedRow>::new();
    match table.get("rows") {
        Some(Value::Array(held)) => {
            for row in held.iter() {
                let cells = match row {
                    Value::Array(cells) => cells,
                    _other => continue,
                };
                if cells.len() != 6 {
                    continue;
                }
                let id = match cell_text(cells, 0) {
                    Some(held) => held,
                    None => continue,
                };
                let date = match cell_text(cells, 1) {
                    Some(held) => held,
                    None => continue,
                };
                let amount = match cell_int(cells, 2) {
                    Some(held) => held,
                    None => continue,
                };
                let currency = match cell_text(cells, 3) {
                    Some(held) => held,
                    None => continue,
                };
                let description = match cell_text(cells, 4) {
                    Some(held) => held,
                    None => continue,
                };
                let counterparty = match cell_text(cells, 5) {
                    Some(held) => held,
                    None => continue,
                };
                rows.push(UnclassifiedRow {
                    id: id,
                    date: date,
                    amount: amount,
                    currency: currency,
                    description: description,
                    counterparty: counterparty,
                });
            }
        }
        _other => {}
    }
    return rows;
}

/// The rows of a `categories` table object: every two-cell `text` pair
/// becomes one [`CategoryRow`}; other rows are skipped.
fn category_rows(table: &Value) -> Vec<CategoryRow> {
    let mut rows = Vec::<CategoryRow>::new();
    match table.get("rows") {
        Some(Value::Array(held)) => {
            for row in held.iter() {
                let cells = match row {
                    Value::Array(cells) => cells,
                    _other => continue,
                };
                if cells.len() != 2 {
                    continue;
                }
                let parent = match cell_text(cells, 0) {
                    Some(held) => held,
                    None => continue,
                };
                let name = match cell_text(cells, 1) {
                    Some(held) => held,
                    None => continue,
                };
                rows.push(CategoryRow {
                    parent: parent,
                    name: name,
                });
            }
        }
        _other => {}
    }
    return rows;
}

/// The text of a table cell by position, `None` when the cell is absent or
/// not a string.
fn cell_text(cells: &[Value], at: usize) -> Option<String> {
    match cells.get(at) {
        Some(Value::String(text)) => Some(text.to_string()),
        _other => None,
    }
}

/// The integer of a table cell by position (`money` and `count` cells arrive
/// as INTEGER numbers), `None` when the cell is absent or not an integer.
fn cell_int(cells: &[Value], at: usize) -> Option<i64> {
    match cells.get(at) {
        Some(Value::Number(held)) => held.as_i64(),
        _other => None,
    }
}

/// The frame state of the `browse` popup of the `import` row: whether it is open, the directory it is browsing, the directory its current `listing` came from (the refresh guard — a listing is computed by `crate::browser::list_dir` ONLY when `dir` differs from this, never per frame), the listing itself, and whether the last listing attempt failed (the popup's error row).
/// The view owns every field; `dispatch_requests` never reads any of them.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct BrowseState {
    /// Whether the popup is showing (`false` after a pick or the X button).
    pub open: bool,
    /// The directory the popup is browsing right now.
    pub dir: String,
    /// The directory the current `listing` was made from — the guard that
    /// keeps the listing to one `list_dir` call per directory change.
    pub listed_dir: String,
    /// The entries of `listed_dir`, in the browser's pinned order.
    pub listing: Vec<BrowseEntry>,
    /// The last listing attempt failed: the popup shows one error row and
    /// stays open.
    pub listing_error: bool,
}

/// The latest `progress` frame the daemon sent, retained as structured state
/// for the view's progress display (T1): the command running, how many of its
/// promised items are done, the file in hand, and the unit the frame counts —
/// every field RAW, exactly as the wire carried it. NO percentage is computed
/// here: the view clamps and labels, the model never guesses a whole-command
/// fraction (honesty over smoothness). Built by [`UiModel::apply_event`],
/// never by anything else.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProgressSnapshot {
    /// The command the frame names, as the wire's `cmd` carried it.
    pub cmd: String,
    /// Items done, raw — may exceed `total` or be negative (the view clamps;
    /// the model stores and never panics).
    pub done: i64,
    /// Items promised, raw; a frame with `total <= 0` is indeterminate and
    /// leaves [`UiModel::progress`] `None` instead.
    pub total: i64,
    /// The file currently worked on, when the frame carries one.
    pub file: Option<String>,
    /// What `done`/`total` count (`Some("bytes")` for a byte-counted phase),
    /// exactly as the wire delivered it.
    pub unit: Option<String>,
}

/// The structured state of the GUI window, as the tests below pin it: the
/// status line, the events log, the pending annotation ids the last
/// `list-pending` listed, the last `affected` count, and the tables of the
/// last `analyze` exactly as the wire delivered them.
#[derive(Debug)]
pub struct UiModel {
    /// What happened around the last command, one line (`done`, `lost: <text>`, or the startup failure of the session open): the events log carries the events themselves, the status says where the session stands.
    /// While a command is live (T5) the line is the live one: the `working: <verb>…` start and every `progress` line after it (see [`UiModel::apply_event`] and [`UiModel::apply_outcome`]).
    pub status: String,
    /// A command forwarded to the session worker is live (T5, D5-A): set together WITH the working status line when the Gui forwards a frame's commands, and cleared by [`UiModel::apply_outcome`] on the outcome of the forwarded batch.
    /// While set, [`UiModel::dispatch_requests`] IGNORES the frame's buttons (the pinned T5 rule: commands while busy are ignored — no cancel plumbing exists).
    pub busy: bool,
    /// The latest wire `progress` frame, retained raw (T1): `None` means no fraction is available — the command never started, the last frame carried `total <= 0` (indeterminate), or a terminal outcome was reached.
    /// The snapshot's fields are raw wire values; NO percentage is computed in the model.
    pub progress: Option<ProgressSnapshot>,
    /// Every event rendered by [`cli::render::render_event`], oldest first
    /// (D4: the same renderer the CLI and the TUI use) — a `progress` frame
    /// is the ONE exception (the D2-A trim): the log carries no progress
    /// line, the snapshot above is the fraction's carrier.
    pub events: Vec<String>,
    /// The annotation ids of the LAST `list-pending` result, in the order the
    /// daemon listed them.
    pub pending: Vec<String>,
    /// The `affected` count of the LAST `set-category` result, if one came.
    pub affected: Option<i64>,
    /// The `tables` payload of the LAST `analyze` result, as the
    /// [`serde_json::Value`] the wire carried (the view shows plain rows).
    pub last_tables: Option<Value>,
    /// The `analyses` of the LAST `list-analyses` result: every analysis name the daemon accepts, built-ins first and plugin-declared names after — the drop-down the view shows.
    /// Empty until the daemon has answered one.
    pub analyses: Vec<AnalysisChoice>,
    /// The state of the `assign categories` window (D20): open flag, the
    /// two listings of the last refresh, and the picked entry.
    pub assign: AssignState,
}

impl UiModel {
    /// An empty window: nothing happened, nothing was listed.
    pub fn new() -> UiModel {
        return UiModel {
            status: String::new(),
            busy: false,
            progress: None,
            events: Vec::<String>::new(),
            pending: Vec::<String>::new(),
            affected: None,
            last_tables: None,
            analyses: Vec::<AnalysisChoice>::new(),
            assign: AssignState::default(),
        };
    }

    /// Fold ONE daemon event into the model: the rendered line goes to the
    /// log (a `progress` line is the exception — the D2-A trim, T1: the
    /// structured snapshot carries it instead), and a `result` payload additionally grows the structured fields.
    /// The terminal event of a command arrives here too — the caller's `cli::session::Client::run` hands it to the closure like every other one — and needs nothing special: the rendered line IS what the user sees.
    pub fn apply_event(&mut self, event: &Event) {
        let line = cli::render::render_event(event);
        // The live status rule of T5 (pinned): every `progress` event REWRITES the status line with its own rendered line — the shared renderer is the line's ONE rendering, and the rules of issue #21 mean the line says nothing a phase could wait for: a phase may end with done < total and a `progress` frame may arrive before an `error` terminal.
        // A `log` event (and every other event) leaves the status alone and only appends to the log.
        match event {
            Event::Progress(cmd, done, total, file, unit) => {
                self.status = line.to_string();
                // The structured snapshot (T1): the latest frame ALWAYS
                // replaces — even across a cmd/phase change and a `done`
                // reset (no monotonicity check in the model: honesty over
                // smoothness).
                // A `total <= 0` frame is indeterminate and clears the snapshot — defensive: the wire normally emits NOTHING for an indeterminate phase.
                if *total > 0 {
                    self.progress = Some(ProgressSnapshot {
                        cmd: cmd.clone(),
                        done: *done,
                        total: *total,
                        file: file.clone(),
                        unit: unit.clone(),
                    });
                } else {
                    self.progress = None;
                }
            }
            _other => {}
        }
        // The D2-A trim (T1): a `progress` line is NOT pushed to the log — the view has the structured snapshot, the log does not repeat the fraction.
        // Every other variant pushes exactly as before.
        if !matches!(event, Event::Progress(..)) {
            self.events.push(line);
        }
        match event {
            Event::Result(cmd, payload) => {
                // `affected` of a `set-category` result (the doc example
                // `core-event-result-affected`): an integer, or nothing.
                match payload.get("affected") {
                    Some(Value::Number(held)) => match held.as_i64() {
                        Some(count) => {
                            self.affected = Some(count);
                        }
                        None => {}
                    },
                    _other => {}
                }
                // The `pending` list of a `list-pending` result, by its `annotation` ids (the doc example `core-event-result-pending`).
                // A listed empty list clears the model — the confirmation of a pending link removes it, and the plan's re-listing shows it gone.
                // A result without the key at all leaves the LAST listing standing.
                match payload.get("pending") {
                    Some(Value::Array(entries)) => {
                        let mut ids = Vec::<String>::new();
                        for entry in entries.iter() {
                            match entry.get("annotation") {
                                Some(Value::String(id)) => {
                                    ids.push(id.to_string());
                                }
                                _other => {}
                            }
                        }
                        self.pending = ids;
                    }
                    Some(_other) => {
                        self.pending = Vec::<String>::new();
                    }
                    None => {}
                }
                // The `tables` of an `analyze` result ONLY, kept verbatim
                // for the view's plain rows: the tables block IS the analyze
                // result's block (D2), so a `list-unclassified` refresh must
                // NOT overwrite it — the assign window's refresh feeds
                // `assign.entries` through the separate fold below, and
                // automatic re-analysis after a mutating action is a possible
                // future extension, out of scope.
                if cmd == "analyze" {
                    match payload.get("tables") {
                        Some(tables) => {
                            self.last_tables = Some(tables.clone());
                        }
                        None => {}
                    }
                }
                // The `analyses` of a `list-analyses` result (the doc example `core-event-result-list-analyses`): an entry's `name` and `source` keys, both strings; a `source` of an unknown kind skips the entry (forward compatibility), and so does an entry missing either key.
                // A listed NON-array clears the list; a result without the key at all leaves the LAST listing standing.
                match payload.get("analyses") {
                    Some(Value::Array(entries)) => {
                        let mut choices = Vec::<AnalysisChoice>::new();
                        for entry in entries.iter() {
                            let name = match entry.get("name") {
                                Some(Value::String(name)) => name.to_string(),
                                _other => continue,
                            };
                            let source = match entry.get("source") {
                                Some(Value::String(source))
                                    if source.as_str() == SOURCE_BUILTIN
                                        || source.as_str() == SOURCE_PLUGIN =>
                                {
                                    source.to_string()
                                }
                                _other => continue,
                            };
                            choices.push(AnalysisChoice {
                                name: name,
                                source: source,
                            });
                        }
                        self.analyses = choices;
                    }
                    Some(_other) => {
                        self.analyses = Vec::<AnalysisChoice>::new();
                    }
                    None => {}
                }
                // The tables of the two `assign` listings (D32): the ONE
                // table named `unclassified` feeds `assign.entries` (and
                // re-anchors the picked entry), the one named `categories`
                // feeds `assign.categories`; every other table — the
                // `analyze` ones first of all — leaves the assign state
                // untouched.
                match payload.get("tables") {
                    Some(Value::Array(held)) => {
                        for table in held.iter() {
                            let name = match table.get("name") {
                                Some(Value::String(name)) => name.to_string(),
                                _other => continue,
                            };
                            if name == "unclassified" {
                                self.set_unclassified_entries(unclassified_rows(table));
                            } else if name == "categories" {
                                self.assign.categories = category_rows(table);
                            }
                        }
                    }
                    _other => {}
                }
            }
            _other => {}
        }
    }

    /// Fold the terminal outcome of a forwarded command into the live
    /// state (T5): the command is over, `busy` clears, and the status line
    /// says where the session stands — the SAME mapping the pre-T5 blocking runner set at command end (`done`, `error`, the `ended:` line, the `lost:` line).
    /// The drop-the-lost-session-and-re-open consequence of `Lost`/`Ended` belongs to the session worker, never to the model (the headless gate).
    pub fn apply_outcome(&mut self, outcome: &cli::session::Outcome) {
        self.busy = false;
        // EVERY outcome kind clears the snapshot (Done incl. a folded
        // Cancelled, Error, Ended, Lost): no fraction survives the command.
        self.progress = None;
        match outcome {
            // The terminal event was rendered into the log by
            // `apply_event` already; the status only says where the
            // session stands.
            cli::session::Outcome::Done(_event) => {
                self.status = "done".to_string();
            }
            cli::session::Outcome::Error(_event) => {
                self.status = "error".to_string();
            }
            cli::session::Outcome::Ended => {
                // Reachable only if this window ever sends `shutdown`,
                // which it does NOT (D9): the worker drops the closed
                // session either way, and the next submit re-opens one.
                self.status = "ended: daemon shut down".to_string();
            }
            cli::session::Outcome::Lost(reason) => {
                // The status shows the loss; the NEXT submit re-opens the
                // session (the worker's side of the convention).
                self.status = format!("lost: {reason}");
            }
        }
    }

    /// Replace the `assign` entries with the newest `unclassified` listing,
    /// re-anchoring `picked`: the picked entry followed its id to the new
    /// list when it is still there (the list order of the daemon is the
    /// date order of the store, so the index may well move), and `picked`
    /// drops to `None` the moment the entry left the list — the edge case's
    /// stale rule, never a dangling index.
    fn set_unclassified_entries(&mut self, rows: Vec<UnclassifiedRow>) {
        let anchor: Option<String> = match self.assign.picked {
            Some(at) => match self.assign.entries.get(at) {
                Some(entry) => Some(entry.id.to_string()),
                None => None,
            },
            None => None,
        };
        self.assign.entries = rows;
        match anchor {
            Some(id) => {
                self.assign.picked = match self.assign.entries.iter().position(|row| row.id == id) {
                    Some(at) => Some(at),
                    None => None,
                };
            }
            None => {
                self.assign.picked = None;
            }
        }
    }

    /// The id of the entry the `assign` window has picked, `None` when no
    /// entry stands picked (index stale or none).
    fn assign_picked_id(&self) -> Option<String> {
        match self.assign.picked {
            Some(at) => match self.assign.entries.get(at) {
                Some(entry) => Some(entry.id.to_string()),
                None => None,
            },
            None => None,
        }
    }

    /// The indices, into the FULL `entries` vec (the daemon's order: date,
    /// then id), of the entries whose fields match `query`.
    ///
    /// D6: the model exposes FULL-VEC indices and the view maps row clicks
    /// through them, so a filtered-LOCAL index can never pick the wrong
    /// entry — the returned `usize` is always a valid position in
    /// `self.assign.entries`, never a position in the filtered view.
    ///
    /// D1: ALL fields are matched through ONE concatenated haystack scored
    /// by ONE `Pattern::score` — "type a text and if it fits anywhere it
    /// works". The single haystack is what keeps negation correct: `!foo`
    /// excludes an entry whose ANY field holds `foo`, which per-field
    /// patterns could never express (and `MultiPattern` would AND across
    /// columns — the wrong semantics).
    ///
    /// An empty or whitespace-only query matches every entry (the matcher's
    /// empty-pattern `Some(0)` behavior). The result keeps the daemon's
    /// order (D8): filtering only removes rows, it never reorders them.
    pub fn assign_filtered_indices(&self, query: &str) -> Vec<usize> {
        if query.trim().len() == 0 {
            return (0..self.assign.entries.len()).collect();
        }
        // Smart case + smart normalization are the matcher's defaults (the
        // Helix precedent); parsing is infallible, so a lone `'`, `!`, `$`
        // or `^` parses as a literal/empty atom instead of panicking.
        let pattern = Pattern::parse(query, CaseMatching::Smart, Normalization::Smart);
        let mut matcher = Matcher::default();
        // The codepoint buffer is reused across entries; `Utf32Str::new`
        // clears and refills it per haystack, so one buffer serves the loop.
        let mut buf: Vec<char> = Vec::new();
        let mut indices = Vec::<usize>::new();
        for (index, entry) in self.assign.entries.iter().enumerate() {
            // The haystack carries the FULL untruncated fields — the display
            // label truncates the description, but the filter must see what
            // the row actually holds — with the amount in its DISPLAYED form
            // (`money_text_with_currency`), so typing the amount the user
            // reads matches, not the raw minor units.
            let haystack = format!(
                "{} | {} | {} | {}",
                entry.description,
                entry.date,
                crate::graph::money_text_with_currency(entry.amount, &entry.currency),
                entry.counterparty
            );
            if pattern
                .score(Utf32Str::new(&haystack, &mut buf), &mut matcher)
                .is_some()
            {
                indices.push(index);
            }
        }
        return indices;
    }
}

/// One frame of raw widget state: what the text fields hold and which buttons were clicked THIS frame.
/// The view writes it, [`UiModel::dispatch_requests`] reads it (and CONSUMES the window markers), and nothing else does.
#[derive(Debug, Default)]
pub struct Inputs {
    /// The file path of the `import` field.
    pub import_path: String,
    /// The analysis name of the `analyze` field.
    pub analyze_name: String,
    /// The transaction id of the `set-category` field.
    pub set_category_id: String,
    /// The category of the `set-category` field.
    pub set_category_category: String,
    /// The annotation id of the `confirm-annotation` field.
    pub confirm_annotation: String,
    /// The transaction link id of the `confirm-annotation` field, read only
    /// when the reject toggle is off.
    pub confirm_ref: String,
    /// The reject toggle of the `confirm-annotation` row.
    pub reject_toggle: bool,
    /// `list-pending` was clicked this frame.
    pub list_requested: bool,
    /// `import` was clicked this frame.
    pub import_requested: bool,
    /// The frame state of the `browse` popup of the `import` row.
    /// Only the view writes it; no command is ever asked for by it.
    pub import_browse: BrowseState,
    /// `analyze` was clicked this frame.
    pub analyze_requested: bool,
    /// The per-table-position graph mode toggle of the analyze tables: one entry per table of the last analyze result — `false` keeps that table's graph in its default mode, `true` switches it to its alternate mode.
    /// Session-only UI state: the view resizes it to the table count and flips an entry on a toggle click; no command is ever asked for by it.
    pub graph_toggles: Vec<bool>,
    /// `report` (markdown) was clicked this frame.
    pub report_markdown_requested: bool,
    /// `set-category` was clicked this frame.
    pub set_category_requested: bool,
    /// `confirm-annotation` was clicked this frame.
    pub confirm_requested: bool,
    /// The `assign categories` button was clicked this frame: the marker
    /// opens the window and asks for its two refreshes, and [`UiModel::dispatch_requests`]
    /// consumes it (cleared after the two commands were asked for).
    pub assign_open: bool,
    /// The index of an entry row clicked in the window this frame.
    pub assign_pick: Option<usize>,
    /// The display path of a category row clicked in the window this frame.
    pub assign_choose: Option<String>,
    /// The text field of the window's new category, persisting between
    /// frames until a submit consumed it (or the user typed on).
    pub assign_new_name: String,
    /// The window's `add category` button was clicked this frame.
    pub assign_new_submit: bool,
    /// The window's X closed its header this frame: the marker closes `assign.open` WITHOUT clearing the listed data.
    /// The view owns the toolkit-side close (the popup mechanism keeps its open flag in the frame state, and the model is the only writer of `assign.open`), so this marker is the one bridge from the X to the model.
    pub assign_close: bool,
    /// The fuzzy-filter text of the assign-categories window; persists
    /// between frames and list refreshes, cleared when the window is
    /// reopened or on ESC (D2).
    pub assign_filter: String,
}

// The dispatch of this frame's inputs is a method of `UiModel`: the
// `assign` window's markers mutate the model's own assign state, which a
// free function reading `&Inputs` alone could never do.
impl UiModel {
    /// The D1 verbs this frame's inputs ask for, in the order of the fields above.
    /// A requested verb whose required fields are EMPTY is skipped — the user clicked a button but named nothing, and a command missing its one text field would only be the daemon's complaint.
    ///
    /// The commands are the exact typed values the protocol table fixes:
    /// `analyze` and `report` carry no `year` (the current year is the
    /// daemon's default), and every `set-category` carries [`REASON_USER`].
    ///
    /// The `assign` window's markers are read and CONSUMED here, the model mutating its own `assign` state through them: the open marker opens the window and asks for its two refreshes, the pick marker moves `picked`, a category click asks for `set-category` (reason [`REASON_USER`], the id taken from the picked entry) and a refresh, and a new-name submit asks for `add-category` FIRST (the node must exist before `set-category` names it), then `set-category` of the same entry, then the refresh — and resets the text field.
    /// An empty name is no command at all (the same empty-field rule), and the close marker closes the window without clearing the data.
    pub fn dispatch_requests(&mut self, inputs: &mut Inputs) -> Vec<Command> {
        if self.busy {
            // T5 (pinned): commands while busy are IGNORED (no cancel plumbing exists).
            // The frame's `assign` window markers are consumed EVEN while busy — the consumed-the-frame-it-was- clicked rule of the markers below means a click during a live command lands NOWHERE, it is never queued for a later frame.
            // (The plain `*_requested` flags are re-assigned by the view every frame, so nothing else can stand over.)
            inputs.assign_open = false;
            inputs.assign_close = false;
            inputs.assign_pick = None;
            inputs.assign_choose = None;
            inputs.assign_new_submit = false;
            return Vec::<Command>::new();
        }
        let mut commands = Vec::<Command>::new();
        if inputs.import_requested && inputs.import_path.len() > 0 {
            commands.push(Command::Import(inputs.import_path.to_string()));
        }
        if inputs.analyze_requested && inputs.analyze_name.len() > 0 {
            commands.push(Command::Analyze(inputs.analyze_name.to_string(), None));
        }
        if inputs.report_markdown_requested {
            commands.push(Command::Report("markdown".to_string(), None));
        }
        if inputs.list_requested {
            commands.push(Command::ListPending);
        }
        if inputs.set_category_requested
            && inputs.set_category_id.len() > 0
            && inputs.set_category_category.len() > 0
        {
            commands.push(Command::SetCategory(
                inputs.set_category_id.to_string(),
                inputs.set_category_category.to_string(),
                REASON_USER.to_string(),
            ));
        }
        if inputs.confirm_requested && inputs.confirm_annotation.len() > 0 {
            if inputs.reject_toggle {
                commands.push(Command::ConfirmAnnotation(
                    inputs.confirm_annotation.to_string(),
                    ConfirmTarget::Reject,
                ));
            } else if inputs.confirm_ref.len() > 0 {
                commands.push(Command::ConfirmAnnotation(
                    inputs.confirm_annotation.to_string(),
                    ConfirmTarget::Id(inputs.confirm_ref.to_string()),
                ));
            }
        }
        // ---- the `assign categories` window (D20) ----
        // The open button: the window opens and its two lists refresh, the daemon's answers folding through `apply_event`.
        // The marker is consumed the frame it was clicked (the toggle-cleared rule).
        if inputs.assign_open {
            // D2: the filter starts EMPTY on every reopen — the reset fires
            // ONLY on the closed->open transition, so a list refresh (which
            // folds through `apply_event` and never touches `Inputs`) leaves
            // the filter standing.
            if !self.assign.open {
                inputs.assign_filter.clear();
            }
            self.assign.open = true;
            inputs.assign_open = false;
            commands.push(Command::ListUnclassified(None));
            commands.push(Command::ListCategories);
        }
        // The window's X: close WITHOUT clearing the listed data.
        if inputs.assign_close {
            self.assign.open = false;
            inputs.assign_close = false;
        }
        // An entry row clicked: `picked` moves, no command is asked for.
        if let Some(at) = inputs.assign_pick {
            self.assign.picked = Some(at);
            inputs.assign_pick = None;
        }
        // A category row clicked: the picked entry takes that category —
        // `set-category` for the picked entry's id, then the refresh so the
        // list never shows the entry the assignment just classified away.
        match inputs.assign_choose.take() {
            None => {}
            Some(path) => match self.assign_picked_id() {
                Some(id) => {
                    commands.push(Command::SetCategory(
                        id,
                        path.to_string(),
                        REASON_USER.to_string(),
                    ));
                    commands.push(Command::ListUnclassified(None));
                }
                None => {}
            },
        }
        // The `add category` button: the NEW name is appended FIRST (the `set-category` after it needs the node to exist), then the same entry takes it, then the entry list refreshes.
        // The empty name is the model's no-command rule; whenever commands fire, the text field resets so the same name is never submitted twice.
        if inputs.assign_new_submit {
            inputs.assign_new_submit = false;
            if inputs.assign_new_name.len() > 0 {
                let name = inputs.assign_new_name.to_string();
                inputs.assign_new_name = String::new();
                match self.assign_picked_id() {
                    Some(id) => {
                        commands.push(Command::AddCategory(name.to_string(), None));
                        commands.push(Command::SetCategory(
                            id,
                            name.to_string(),
                            REASON_USER.to_string(),
                        ));
                        commands.push(Command::ListUnclassified(None));
                    }
                    None => {}
                }
            }
        }
        return commands;
    }
}

// ============================================================================
// The acceptance of 6.5 lives in `gui/tests/model_headless.rs`: the model is
// tested from OUTSIDE the package, headless, exactly as the view will use it.
// ============================================================================
