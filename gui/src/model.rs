//! The screen model of the GUI — plan item 6.5, the half of the model/view
//! split that is tested HEADLESS: no window, no toolkit, no I/O of any kind.
//!
//! [`UiModel`] is the structured state the window shows,
//! [`UiModel::apply_event`] the one way it grows: every event the daemon sent
//! is rendered for the log by [`cli::render::render_event`] (D4 — the GUI does
//! NOT re-implement the line renderer) AND folded into the structured fields
//! the view reads: a `list-pending` result's `pending` entries give their
//! `annotation` ids in order (`doc/architecture/core-protocol.md`, the
//! `list-pending` result is
//! exactly "the fields a UI needs"), a `set-category` result's `affected` is
//! the number of transactions the learned rule now covers, and an `analyze`
//! result's `tables` are kept as they arrived on the wire
//! ([`serde_json::Value`], shown by the view as plain rows — the GUI does NOT
//! re-render tables specially), and a `list-analyses` result's `analyses`
//! entries name the drop-down choices the analyze row picks from.
//!
//! [`Inputs`] is the raw widget state of one frame — the text fields and the
//! buttons the user touched — and [`dispatch_requests`] is the ONLY reading of
//! it: it turns a frame's state into the D1 verbs to run, each with the
//! reason `doc/architecture/core-protocol.md` fixes for a UI command
//! ([`REASON_USER`]). A requested button whose fields are empty is no command
//! at all: nothing partial is ever sent.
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
/// whether it is a directory (a symlink counts as a file). Built by
/// `crate::browser`, never by anything in this module.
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

/// The frame state of the `browse` popup of the `import` row: whether it is
/// open, the directory it is browsing, the directory its current `listing`
/// came from (the refresh guard — a listing is computed by
/// `crate::browser::list_dir` ONLY when `dir` differs from this, never per
/// frame), the listing itself, and whether the last listing attempt failed
/// (the popup's error row). The view owns every field; `dispatch_requests`
/// never reads any of them.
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

/// The structured state of the GUI window, as the tests below pin it: the
/// status line, the events log, the pending annotation ids the last
/// `list-pending` listed, the last `affected` count, and the tables of the
/// last `analyze` exactly as the wire delivered them.
#[derive(Debug)]
pub struct UiModel {
    /// What happened around the last command, one line (`done`,
    /// `lost: <text>`, or the startup failure of the session open): the
    /// events log carries the events themselves, the status says where the
    /// session stands.
    pub status: String,
    /// Every event rendered by [`cli::render::render_event`], oldest first
    /// (D4: the same renderer the CLI and the TUI use).
    pub events: Vec<String>,
    /// The annotation ids of the LAST `list-pending` result, in the order the
    /// daemon listed them.
    pub pending: Vec<String>,
    /// The `affected` count of the LAST `set-category` result, if one came.
    pub affected: Option<i64>,
    /// The `tables` payload of the LAST `analyze` result, as the
    /// [`serde_json::Value`] the wire carried (the view shows plain rows).
    pub last_tables: Option<Value>,
    /// The `analyses` of the LAST `list-analyses` result: every analysis
    /// name the daemon accepts, built-ins first and plugin-declared names
    /// after — the drop-down the view shows. Empty until the daemon has
    /// answered one.
    pub analyses: Vec<AnalysisChoice>,
}

impl UiModel {
    /// An empty window: nothing happened, nothing was listed.
    pub fn new() -> UiModel {
        return UiModel {
            status: String::new(),
            events: Vec::<String>::new(),
            pending: Vec::<String>::new(),
            affected: None,
            last_tables: None,
            analyses: Vec::<AnalysisChoice>::new(),
        };
    }

    /// Fold ONE daemon event into the model: the rendered line goes to the
    /// log, and a `result` payload additionally grows the structured fields.
    /// The terminal event of a command arrives here too — the caller's
    /// `cli::session::Client::run` hands it to the closure like every other
    /// one — and needs nothing special: the rendered line IS what the user
    /// sees.
    pub fn apply_event(&mut self, event: &Event) {
        self.events.push(cli::render::render_event(event));
        match event {
            Event::Result(_cmd, payload) => {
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
                // The `pending` list of a `list-pending` result, by its
                // `annotation` ids (the doc example
                // `core-event-result-pending`). A listed empty list clears
                // the model — the confirmation of a pending link removes it,
                // and the plan's re-listing shows it gone. A result without
                // the key at all leaves the LAST listing standing.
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
                // The `tables` of an `analyze` result, kept verbatim for the
                // view's plain rows.
                match payload.get("tables") {
                    Some(tables) => {
                        self.last_tables = Some(tables.clone());
                    }
                    None => {}
                }
                // The `analyses` of a `list-analyses` result (the doc
                // example `core-event-result-list-analyses`): an entry's
                // `name` and `source` keys, both strings; a `source` of an
                // unknown kind skips the entry (forward compatibility), and
                // so does an entry missing either key. A listed NON-array
                // clears the list; a result without the key at all leaves
                // the LAST listing standing.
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
            }
            _other => {}
        }
    }
}

/// One frame of raw widget state: what the text fields hold and which
/// buttons were clicked THIS frame. The view writes it, [`dispatch_requests`]
/// reads it, and nothing else does.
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
    /// The frame state of the `browse` popup of the `import` row. Only the
    /// view writes it; no command is ever asked for by it.
    pub import_browse: BrowseState,
    /// `analyze` was clicked this frame.
    pub analyze_requested: bool,
    /// `report` (markdown) was clicked this frame.
    pub report_markdown_requested: bool,
    /// `set-category` was clicked this frame.
    pub set_category_requested: bool,
    /// `confirm-annotation` was clicked this frame.
    pub confirm_requested: bool,
}

/// The D1 verbs this frame's inputs ask for, in the order of the fields
/// above. A requested verb whose required fields are EMPTY is skipped — the
/// user clicked a button but named nothing, and a command missing its one
/// text field would only be the daemon's complaint.
///
/// The commands are the exact typed values the protocol table fixes:
/// `analyze` and `report` carry no `year` (the current year is the daemon's
/// default), and every `set-category` carries [`REASON_USER`].
pub fn dispatch_requests(inputs: &Inputs) -> Vec<Command> {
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
    return commands;
}

// ============================================================================
// The acceptance of 6.5 lives in `gui/tests/model_headless.rs`: the model is
// tested from OUTSIDE the package, headless, exactly as the view will use it.
// ============================================================================
