//! The analysis plugin host of plan item 5.5: the configured analysis plugins
//! of `phin.toml`'s `analysis_plugins` key are run over the merge-on-read view
//! and hand back their tables.
//!
//! This is the in-code form of `doc/architecture/plugin-protocol.md`'s
//! `analyse` verb: the core sends the FULL current dataset in one line
//! ([`analyse_request_line`]) and the plugin answers one `table` line and the
//! `end` terminator ([`table_of_json`] reads it). There is deliberately
//! **no `probe` step for analyses** (planning decision 22): the `probe` verb
//! belongs to importers (`plugin-protocol.md` names it for importers only), so
//! every requested analysis name goes to EVERY configured plugin and a plugin
//! that answers `end` with no table simply declines — no warning, no failure.
//! A plugin that DOES answer `probe` is out of its contract and is refused by
//! name ([`probe_refusal`] again NAMES the plugin, the way Phase 4 pinned its
//! importer-side refusals).
//!
//! The module also carries the LISTING verb `analyses`
//! ([`list_plugin_analyses`], issue #14): the plugin binary ITSELF states
//! which analysis NAMES it provides. Listing is ADVISORY — the declaration
//! never routes dispatch, planning decision 22 stays exactly as it was: the
//! `analyse` verb still goes to EVERY plugin and a decline is still a bare
//! `end`.
//!
//! Two rules of plan item 5.5 hold this module together:
//!
//! * **A plugin failure is never fatal.** Every warning is collected and the
//!   built-in analyses and the other plugins still run
//!   (`plugin-protocol.md`: "a failing importer must not break the whole run",
//!   read the same way for analyses). A plugin table and a built-in table for
//!   the same analysis are BOTH handed to the caller (planning decision 30):
//!   the host never deduplicates and never name-matches, each table appears
//!   exactly once per plugin per requested name.
//! * **Amounts cross the wire as INTEGER MINOR UNITS in both directions**
//!   (`plugin-protocol.md`: "amount is an integer in minor units"), never a
//!   float and never re-scaled — [`json_of_table`] and [`table_of_json`] are
//!   the exact inverse pair on that rule, which is what makes the parity test
//!   of the plan's 5.5 acceptance criterion (`plugin_table_equals_the_builtin_table`)
//!   compare two full [`Table`] values instead of two string renderings.
//!
//! The typed column kinds of `crate::domain::result` are unrepresentable in the
//! doc's original `columns`-of-strings form, so the protocol amended that form
//! with an optional `column_types` list (user decision D-D): one type name per
//! column, `money` / `count` / `date` / `text`, and when it is ABSENT the core
//! infers the kind from the column name ([`inferred_kind`], the exact table the
//! amended doc pins). [`json_of_table`] always emits `column_types`, so the
//! round trip is loss-free.
//!
//! The process plumbing is the shared [`crate::technical::plugin_proc`] (one
//! total timeout budget per child, continuous stderr/stdin pumps — the analysis
//! request is a single line LARGER than a pipe buffer, which is why that pump
//! exists); the discovery of the executables reuses the `plugins` key's checks
//! of [`crate::technical::transport_cfg`] including the executable-bit check of
//! upstream issue #2 (planning decision 29).

use std::path::Path;

use serde_json::Map;
use serde_json::Value;

use crate::domain::category;
use crate::domain::classify::Classification;
use crate::domain::result;
use crate::domain::result::Cell;
use crate::domain::result::Column;
use crate::domain::result::Kind;
use crate::domain::result::Table;
use crate::domain::result::add_row;
use crate::technical::analyse_categories::UNKNOWN_LABEL;
use crate::technical::plugin_proc;
use crate::technical::plugin_proc::LineRead;
use crate::technical::plugin_proc::ProcessHandle;
use crate::technical::plugin_proc::RunError;
use crate::technical::plugin_proc::StartError;
use crate::technical::plugin_proc::Summary;
use crate::technical::transport_cfg::ConfigIssue;
use crate::technical::transport_cfg::analysis_plugins_from_config as analysis_plugin_paths;
use crate::technical::transport_cfg::plugin_program_issue;
use crate::technical::transport_cfg::plugin_program_path;
use crate::technical::view;

/// The plugin timeout default of `doc/architecture/plugin-protocol.md` ("the
/// core kills a plugin after a configurable timeout (default 60 s)") for an
/// ANALYSIS plugin; [`analysis_plugins_from_config`] hands it to every plugin
/// discovered from `phin.toml`, while a test [`AnalysisPlugin`] carries 1 or 30
/// seconds instead. It is the SAME documented default as the importer host's
/// `DEFAULT_PLUGIN_TIMEOUT_SECS` — one doc sentence, two hosts.
pub const DEFAULT_ANALYSIS_TIMEOUT_SECS: u64 = 60;

/// Every wire line carries the version integer `v` of the plugin protocol.
const WIRE_VERSION: i64 = 1;

/// The one verb of an analysis request (`plugin-protocol.md`: "`analyse` for
/// analyses").
const CMD_ANALYSE: &str = "analyse";

/// The LISTING verb of an analysis plugin (`plugin-protocol.md`:
/// "`analyses` (analysis plugin)"): it asks which analysis names the plugin
/// provides. Answering it is listing-only (issue #14) — it never grants or
/// refuses anything, dispatch stays with decision 22. Public for the
/// core/GUI side that assembles the list of analysable names.
pub const CMD_ANALYSES: &str = "analyses";

/// Plugin events of the `analyse` conversation.
const EVENT_TABLE: &str = "table";
const EVENT_END: &str = "end";
const EVENT_ERROR: &str = "error";
const EVENT_PROBE: &str = "probe";

/// The event with which an analysis plugin answers [`CMD_ANALYSES`]
/// (`plugin-protocol.md`, the `analyses` example); public like the verb it
/// belongs to.
pub const EVENT_ANALYSES: &str = "analyses";

/// One configured analysis plugin: an executable argv plus the name the host
/// reports failures under (the CONFIGURED path string of `analysis_plugins`,
/// exactly like the importer host names its plugin importers).
///
/// There is no `probe` step and no dialect to remember (planning decision 22),
/// so the host carries nothing across requests but its argv, its name and the
/// one timeout window of the child.
pub struct AnalysisPlugin {
    /// `argv` of the child: `argv[0]` is the resolved executable path
    /// ([`plugin_program_path`]); a plugin taking arguments is configured as a
    /// shell wrapper, per `data-files.md`.
    pub argv: Vec<String>,
    /// The CONFIGURED path string verbatim; every warning names it.
    pub name: String,
    /// The ONE overall window of this child, in seconds
    /// ([`DEFAULT_ANALYSIS_TIMEOUT_SECS`] for a discovered plugin).
    pub timeout_secs: u64,
}

/// The analysis plugins a run consults, discovered from the
/// `analysis_plugins` key of `<data dir>/phin.toml` (plan item 5.5, user
/// decision D-C).
///
/// * The SAME typed route and the SAME rules as the importer host's
///   `exec_importers`, because `data-files.md` fixes ONE rule for BOTH plugin
///   keys: an array of executable path STRINGS, relative paths resolved
///   against the DATA DIRECTORY, absolute paths kept as given.
/// * A malformed key is the typed [`ConfigIssue::PluginsNotStrings`] of
///   [`crate::technical::transport_cfg::analysis_plugins_from_config`] with an
///   EMPTY plugin list — nothing is handed out from a half-read list — and a
///   missing key or file is the plugin-less run with NO complaint.
/// * A configured entry that cannot be started is the typed
///   [`ConfigIssue::PluginNotFound`] (missing, or a directory) or
///   [`ConfigIssue::PluginNotExecutable`] (mode carries no executable bit,
///   upstream issue #2) naming the CONFIGURED path — the shared
///   [`plugin_program_issue`] check of planning decision 29, so the two
///   plugin keys cannot disagree about what an executable is. The entries that
///   pass are still handed out, so one broken path never costs the run the
///   other plugins.
/// * The name of a plugin is the CONFIGURED path string; the timeout is
///   [`DEFAULT_ANALYSIS_TIMEOUT_SECS`].
pub fn analysis_plugins_from_config(data_dir: &Path) -> (Vec<AnalysisPlugin>, Vec<ConfigIssue>) {
    let (paths, issues) = analysis_plugin_paths(data_dir);
    if issues.len() > 0 {
        return (Vec::<AnalysisPlugin>::new(), issues);
    }
    let mut plugins = Vec::<AnalysisPlugin>::new();
    let mut complaints = Vec::<ConfigIssue>::new();
    for configured in paths {
        match plugin_program_issue(&configured, data_dir) {
            None => {
                plugins.push(AnalysisPlugin {
                    argv: vec![plugin_program_path(&configured, data_dir)],
                    name: configured.to_string(),
                    timeout_secs: DEFAULT_ANALYSIS_TIMEOUT_SECS,
                });
            }
            Some(issue) => {
                complaints.push(issue);
            }
        }
    }
    return (plugins, complaints);
}

/// The `analyse` request of `doc/architecture/plugin-protocol.md` as one wire
/// line: the FULL current dataset in one line, `categories` as
/// `{"parent":"","name":"food"}` pairs, and `year` `null` when the caller asked
/// for no year, i.e. for the whole dataset.
///
/// The keys are inserted in the doc example's order — `v`, `cmd`, `name`,
/// `transactions`, `categories`, `year` — and the transaction objects carry
/// exactly the doc's field set (`date, amount, currency, description,
/// counterparty, source, category`), `category` being the DERIVED classification
/// of the merge-on-read view and the string `unknown` for
/// [`Classification::Unknown`] (the spelling [`crate::technical::analyse_categories`]
/// groups those under). `id` is NOT sent: `plugin-protocol.md` fixes that the
/// core computes it and plugins do not need it.
///
/// Amounts go out as the stored INTEGER minor units, untouched — this function
/// does not scale, round or format anything (Q1).
///
/// The categories travel in the tree's walk order — root first, then each
/// subtree in file order — because the pinned signature carries the
/// [`category::Tree`], whose node list is private (its accessors are `roots`
/// and `children`), while `store_sidefiles::read_categories` would need the raw
/// `categories.csv` text this host is not given. That is the order the doc's own
/// example shows (a parent directly before its child); the SET of pairs is the
/// same either way. See the handoff notes of plan item 5.5.
pub fn analyse_request_line(
    name: &str,
    entries: &[view::Entry],
    tree: &category::Tree,
    year: Option<i64>,
) -> String {
    let mut transactions = Vec::<Value>::new();
    for entry in entries.iter() {
        transactions.push(transaction_of_entry(entry));
    }
    let mut request = Map::<String, Value>::new();
    request.insert("v".to_string(), Value::from(WIRE_VERSION));
    request.insert("cmd".to_string(), Value::from(CMD_ANALYSE));
    request.insert("name".to_string(), Value::from(name));
    request.insert("transactions".to_string(), Value::Array(transactions));
    request.insert("categories".to_string(), Value::Array(categories_of(tree)));
    request.insert(
        "year".to_string(),
        match year {
            None => Value::Null,
            Some(value) => Value::from(value),
        },
    );
    // The repo builds every wire object with `serde_json` and WITHOUT the
    // `preserve_order` feature, so the keys are written in the lexicographic
    // order of the map — the module doc of `core/src/protocol/writer` says so
    // plainly; the insertion order above is the doc's reading order and the
    // plugin protocol's objects are matched by KEY, not by position — which is
    // what the doc-shape test asserts (the same SET of keys).
    return Value::Object(request).to_string();
}

/// The `analyses` request of `doc/architecture/plugin-protocol.md` as one
/// wire line: the LISTING verb that asks which analysis names the plugin
/// provides, carrying NOTHING but `v` and `cmd` — no dataset, no name, no
/// year. Same key-order caveat as [`analyse_request_line`]: the map writes
/// `cmd` before `v`, the doc example shows the doc's reading order, and the
/// wire is matched by KEY.
pub fn analyses_request_line() -> String {
    let mut request = Map::<String, Value>::new();
    request.insert("v".to_string(), Value::from(WIRE_VERSION));
    request.insert("cmd".to_string(), Value::from(CMD_ANALYSES));
    return Value::Object(request).to_string();
}

/// Encode a table as the JSON object of the plugin protocol's table event:
/// `name`, `columns`, `column_types` and `rows`, with money and count cells as
/// INTEGER numbers and date and text cells as strings.
///
/// `column_types` is emitted on EVERY encode (user decision D-D) even though
/// the protocol makes it optional, because this function is the exact inverse
/// of [`table_of_json`]: emitting it is what makes the round trip loss-free
/// instead of leaving a `count` column to the column-name guess.
pub fn json_of_table(table: &Table) -> Value {
    let mut columns = Vec::<Value>::new();
    let mut column_types = Vec::<Value>::new();
    for column in table.columns.iter() {
        columns.push(Value::String(column.name.to_string()));
        column_types.push(Value::String(result::kind_name(column.kind).to_string()));
    }
    let mut rows = Vec::<Value>::new();
    for row in table.rows.iter() {
        let mut cells = Vec::<Value>::new();
        for cell in row.iter() {
            cells.push(match cell {
                Cell::Money(amount) => Value::from(*amount),
                Cell::Count(count) => Value::from(*count),
                Cell::Date(date) => Value::String(date.to_string()),
                Cell::Text(text) => Value::String(text.to_string()),
            });
        }
        rows.push(Value::Array(cells));
    }
    let mut held = Map::<String, Value>::new();
    held.insert("name".to_string(), Value::String(table.name.to_string()));
    held.insert("columns".to_string(), Value::Array(columns));
    held.insert("column_types".to_string(), Value::Array(column_types));
    held.insert("rows".to_string(), Value::Array(rows));
    return Value::Object(held);
}

/// Decode the plugin protocol's table object into a typed [`Table`], the exact
/// inverse of [`json_of_table`].
///
/// `column_types` is OPTIONAL (user decision D-D): absent, the kind of a column
/// comes from its name ([`inferred_kind`]); present, it must hold ONE entry per
/// column and each entry names a kind through [`result::kind_of_name`] (an
/// unknown word is `text`, the least assuming reading of a column whose type
/// was mis-named). A plugin that LIES about its table is reported, never
/// guessed around: a length mismatch, a non-integer under a `money`/`count`
/// column, or a non-string under a `date`/`text` column is a typed error
/// naming the column or the row. A STRING under a `date` column IS TRUSTED as
/// it arrives: this host validates no canonical `YYYY-MM-DD` shape here (no
/// validation in this phase), and the renderer renders such a cell as-is.
pub fn table_of_json(held: &Value) -> Result<Table, String> {
    let name = match held.get("name").and_then(Value::as_str) {
        None => {
            return Err("a table event must carry a string \"name\"".to_string());
        }
        Some(name) => name.to_string(),
    };
    let columns = match held.get("columns") {
        None => {
            return Err(format!("table {name} carries no \"columns\" array"));
        }
        Some(Value::Array(columns)) => columns,
        Some(_other) => {
            return Err(format!(
                "table {name} has a \"columns\" value that is not an array"
            ));
        }
    };
    let mut header = Vec::<Column>::new();
    for column in columns.iter() {
        match column.as_str() {
            None => {
                return Err(format!(
                    "table {name} carries a column that is not a string"
                ));
            }
            Some(one) => {
                header.push(Column {
                    name: one.to_string(),
                    kind: Kind::Text,
                });
            }
        }
    }
    match held.get("column_types") {
        // D-D's absent case: infer per column name.
        None => {
            for column in header.iter_mut() {
                column.kind = inferred_kind(column.name.as_str());
            }
        }
        Some(Value::Array(types)) => {
            if types.len() != header.len() {
                return Err(format!(
                    "table {name} carries {} column_types for {} columns",
                    types.len(),
                    header.len()
                ));
            }
            for index in 0..header.len() {
                match types[index].as_str() {
                    None => {
                        return Err(format!(
                            "table {name} has a column_types entry that is not a string"
                        ));
                    }
                    Some(one) => {
                        header[index].kind = result::kind_of_name(one);
                    }
                }
            }
        }
        Some(_other) => {
            return Err(format!(
                "table {name} has a \"column_types\" value that is not an array"
            ));
        }
    }
    let rows = match held.get("rows") {
        None => {
            return Err(format!("table {name} carries no \"rows\" array"));
        }
        Some(Value::Array(rows)) => rows,
        Some(_other) => {
            return Err(format!(
                "table {name} has a \"rows\" value that is not an array"
            ));
        }
    };
    let mut decoded_rows = Vec::<Vec<Cell>>::new();
    for (number, row) in rows.iter().enumerate() {
        let cells = match row {
            Value::Array(cells) => cells,
            _other => {
                return Err(format!(
                    "row {number} of table {name} is not an array of cells"
                ));
            }
        };
        if cells.len() != header.len() {
            return Err(format!(
                "row {number} has {} cells, {} expected",
                cells.len(),
                header.len()
            ));
        }
        let mut decoded = Vec::<Cell>::new();
        for (index, cell) in cells.iter().enumerate() {
            match cell_of_json(cell, &header[index], number) {
                Err(reason) => {
                    return Err(reason);
                }
                Ok(decoded_cell) => {
                    decoded.push(decoded_cell);
                }
            }
        }
        decoded_rows.push(decoded);
    }
    let mut table = Table {
        name: name.to_string(),
        columns: header,
        rows: Vec::<Vec<Cell>>::new(),
    };
    for row in decoded_rows {
        // The kinds were just checked cell by cell against the columns, so
        // `add_row` cannot reject here; the table's own check stays on the path
        // rather than being bypassed, and a rejection stays a typed error.
        match add_row(&mut table, row) {
            Ok(()) => {}
            Err(reason) => {
                return Err(format!(
                    "a row of table {name} does not fit its own columns: {reason:?}"
                ));
            }
        }
    }
    return Ok(table);
}

/// Run the requested analyses through the configured plugins.
///
/// One process per plugin per run (`plugin-protocol.md`'s process lifecycle),
/// and EVERY requested name goes to EVERY configured plugin — there is no
/// `probe` step to sort plugins out first (planning decision 22), and no name
/// is matched against a plugin either. A plugin answering `end` with no table
/// declines silently; a plugin that fails contributes a warning and NOTHING
/// else, and the run continues with the next plugin and with the built-in
/// analyses of the caller (plan item 5.5: "a plugin failure is never fatal").
///
/// The tables are returned in plugin order, then in request order; the host
/// never deduplicates and never compares a plugin table against a built-in one
/// (planning decision 30).
pub fn run_plugin_analyses(
    plugins: &[AnalysisPlugin],
    names: &[String],
    entries: &[view::Entry],
    tree: &category::Tree,
    year: Option<i64>,
) -> (Vec<Table>, Vec<String>) {
    let mut tables = Vec::<Table>::new();
    let mut warnings = Vec::<String>::new();
    if names.is_empty() {
        // Nothing to ask: no process is started for an empty request list.
        return (tables, warnings);
    }
    for plugin in plugins.iter() {
        let (plugin_tables, complaint) = run_one_plugin(plugin, names, entries, tree, year);
        tables.extend(plugin_tables);
        match complaint {
            None => {}
            Some(warning) => {
                warnings.push(warning);
            }
        }
    }
    return (tables, warnings);
}

/// One plugin's whole run: its child is started ONCE, every name is asked in
/// order, and the answer is the tables it handed back plus — when the plugin
/// failed — the ONE warning naming it ([`None`] when it stayed clean).
///
/// The child is always ended: [`ProcessHandle::finish`] is the one exit path of
/// every child, taken on every failure branch and after the last request.
fn run_one_plugin(
    plugin: &AnalysisPlugin,
    names: &[String],
    entries: &[view::Entry],
    tree: &category::Tree,
    year: Option<i64>,
) -> (Vec<Table>, Option<String>) {
    let mut tables = Vec::<Table>::new();
    let mut process =
        match plugin_proc::start(&plugin.argv, plugin.name.as_str(), plugin.timeout_secs) {
            Ok(process) => process,
            // The discovery check of [`plugin_program_issue`] normally rules this
            // out before the run; if the OS refuses anyway, THAT plugin is done
            // and the others keep their turn.
            Err(reason) => {
                return (tables, Some(start_failure(plugin.name.as_str(), reason)));
            }
        };
    for name in names.iter() {
        match ask_one(
            plugin.name.as_str(),
            &mut process,
            name,
            entries,
            tree,
            year,
            &mut tables,
        ) {
            Ok(()) => {}
            // `ask_one` already ended the child when it needed the exit status
            // and the stderr text; this is the idempotent backstop for the
            // branches that only refused a request.
            Err(warning) => {
                let _ = process.finish();
                return (tables, Some(warning));
            }
        }
    }
    // The run ends here: the child is killed and reaped exactly like the
    // importer host does at its terminator, and its exit status is NOT read —
    // a plugin still waiting on its stdin is killed BY THE CORE, so every
    // plugin that stays alive would otherwise be a false report. A plugin that
    // dies on its own is caught on the `Closed`/`Io` branch above, where the
    // status and the stderr text ARE named.
    let _ = process.finish();
    return (tables, None);
}

/// Ask one plugin for one named analysis: write the request line, then read its
/// answer — one `table` at a time, until the `end` terminator.
///
/// `Ok(())` means the plugin answered the terminator (possibly with no table at
/// all, which is a silent decline). `Err(text)` is the ONE warning to report
/// for this plugin, and the caller stops asking it — every branch there has
/// already ended the child, so no half-read conversation is left behind.
fn ask_one(
    plugin_name: &str,
    process: &mut ProcessHandle,
    analysis: &str,
    entries: &[view::Entry],
    tree: &category::Tree,
    year: Option<i64>,
    tables: &mut Vec<Table>,
) -> Result<(), String> {
    match process.send(&analyse_request_line(analysis, entries, tree, year)) {
        Ok(()) => {}
        // The child's stdin pipe is gone (its writer thread died): report it in
        // the crashed-child shape, naming the plugin.
        Err(RunError::Io(reason)) => {
            let died = process.finish();
            return Err(child_failure(
                plugin_name,
                &format!("its {analysis} request could not be written ({reason})"),
                died,
            ));
        }
        Err(RunError::Closed) => {
            let died = process.finish();
            return Err(child_failure(
                plugin_name,
                &format!("its input was closed before the {analysis} request"),
                died,
            ));
        }
    }
    loop {
        match process.read_line() {
            LineRead::Text(line) => {
                let held = match parse_line(&line) {
                    None => {
                        return Err(invalid_line(plugin_name));
                    }
                    Some(held) => held,
                };
                match event_of(&held) {
                    Some(EVENT_TABLE) => {
                        match table_of_json(&held) {
                            Ok(table) => {
                                tables.push(table);
                            }
                            // A table the plugin cannot actually fill is the
                            // SAME refusal as an unreadable line: reported, and
                            // this plugin is done.
                            Err(_reason) => {
                                return Err(invalid_line(plugin_name));
                            }
                        }
                    }
                    Some(EVENT_END) => {
                        return Ok(());
                    }
                    Some(EVENT_ERROR) => {
                        // The event names the plugin; the host re-names it with
                        // the CONFIGURED name so the caller can point at it.
                        let reported = match held.get("text").and_then(Value::as_str) {
                            None => {
                                format!("error line: [{line}]")
                            }
                            Some(text) => text.to_string(),
                        };
                        return Err(format!(
                            "analysis plugin {plugin_name} reported: {reported}"
                        ));
                    }
                    Some(EVENT_PROBE) => {
                        return Err(probe_refusal(plugin_name));
                    }
                    // An event this contract does not define (or a line with no
                    // `event` at all) is an invalid answer, exactly like a line
                    // that is not JSON.
                    _other => {
                        return Err(invalid_line(plugin_name));
                    }
                }
            }
            LineRead::TimedOut => {
                // The configured window is what the text names, never the
                // remainder of it.
                let _ = process.finish();
                return Err(timeout_warning(plugin_name, process.timeout_secs()));
            }
            LineRead::Closed => {
                let died = process.finish();
                return Err(child_failure(
                    plugin_name,
                    "closed its output before the end terminator",
                    died,
                ));
            }
            LineRead::Io(reason) => {
                let died = process.finish();
                return Err(child_failure(
                    plugin_name,
                    &format!("its output could not be read ({reason})"),
                    died,
                ));
            }
        }
    }
}

/// The core's OWN listing pass over the analysis plugins (issue #14, user
/// decision on names): every plugin is asked — through a child of its own —
/// which analysis names it provides, via the `analyses` request of
/// `plugin-protocol.md` ([`analyses_request_line`]). The declared names come
/// back in CONFIGURATION order, each plugin's own declaration order kept.
///
/// Listing is ADVISORY: a declared name only JOINS THE LIST of analysable
/// names. Dispatch stays exactly as decision 22 has it — every requested
/// name still goes to every plugin, and a plugin that never answers the
/// `analyses` request (an old plugin's `error unknown-command`, or a timeout)
/// simply declares nothing and loses nothing.
///
/// Every warning NAMES its plugin and never stops the listing: the next
/// plugin still gets its turn, no branch panics or retries, and every child
/// is finished on every path — exactly the lifecycle rule of
/// [`run_one_plugin`].
pub fn list_plugin_analyses(plugins: &[AnalysisPlugin]) -> (Vec<String>, Vec<String>) {
    let mut names = Vec::<String>::new();
    let mut warnings = Vec::<String>::new();
    for plugin in plugins.iter() {
        warnings.extend(list_one_plugin(plugin, &mut names));
    }
    return (names, warnings);
}

/// One plugin's listing turn: start its child, send the ONE `analyses`
/// request line, and read its answer until the `end` terminator — the
/// declared names are APPENDED to `names`, and the returned [`Vec`] holds
/// this plugin's warnings (empty when it declared cleanly). A non-string
/// entry of the `names` array is SKIPPED with a warning of its own; the
/// answer is then read to its terminator (partial collection is allowed).
///
/// Every branch ends the child through [`ProcessHandle::finish`], the one
/// exit path of every child; the timeout is the plugin's OWN window, no new
/// timeout constant exists.
fn list_one_plugin(plugin: &AnalysisPlugin, names: &mut Vec<String>) -> Vec<String> {
    let mut complaints = Vec::<String>::new();
    let mut process =
        match plugin_proc::start(&plugin.argv, plugin.name.as_str(), plugin.timeout_secs) {
            Ok(process) => process,
            Err(reason) => {
                complaints.push(start_failure(plugin.name.as_str(), reason));
                return complaints;
            }
        };
    match process.send(&analyses_request_line()) {
        Ok(()) => {}
        // The child's stdin pipe is gone: the crashed-child shape, naming the
        // plugin, exactly as `ask_one` reports a request it could not write.
        Err(RunError::Io(reason)) => {
            let died = process.finish();
            complaints.push(child_failure(
                plugin.name.as_str(),
                &format!("its analyses request could not be written ({reason})"),
                died,
            ));
            return complaints;
        }
        Err(RunError::Closed) => {
            let died = process.finish();
            complaints.push(child_failure(
                plugin.name.as_str(),
                "closed its input before the analyses request",
                died,
            ));
            return complaints;
        }
    }
    loop {
        match process.read_line() {
            LineRead::Text(line) => {
                let held = match parse_line(&line) {
                    None => {
                        let _ = process.finish();
                        complaints.push(invalid_line(plugin.name.as_str()));
                        return complaints;
                    }
                    Some(held) => held,
                };
                match event_of(&held) {
                    Some(EVENT_ANALYSES) => match held.get("names") {
                        None => {
                            let _ = process.finish();
                            complaints.push(names_failure(plugin.name.as_str()));
                            return complaints;
                        }
                        Some(Value::Array(rows)) => {
                            for row in rows.iter() {
                                match row.as_str() {
                                    None => {
                                        complaints.push(format!(
                                            "analysis plugin {} declared a name that is not a string",
                                            plugin.name
                                        ));
                                    }
                                    Some(declared) => {
                                        names.push(declared.to_string());
                                    }
                                }
                            }
                        }
                        Some(_other) => {
                            let _ = process.finish();
                            complaints.push(names_failure(plugin.name.as_str()));
                            return complaints;
                        }
                    },
                    Some(EVENT_END) => {
                        let _ = process.finish();
                        return complaints;
                    }
                    Some(EVENT_ERROR) => {
                        // The SAME reported shape `ask_one` pins: the plugin
                        // named by its CONFIGURED path, the text it reported.
                        let reported = match held.get("text").and_then(Value::as_str) {
                            None => {
                                format!("error line: [{line}]")
                            }
                            Some(text) => text.to_string(),
                        };
                        let _ = process.finish();
                        complaints.push(format!(
                            "analysis plugin {plugin_name} reported: {reported}",
                            plugin_name = plugin.name
                        ));
                        return complaints;
                    }
                    // Anything else (`table`, `probe`, an unknown event, a
                    // line with no `event`): this child is done declaring.
                    _other => {
                        let _ = process.finish();
                        complaints.push(unexpected_answer(plugin.name.as_str()));
                        return complaints;
                    }
                }
            }
            LineRead::TimedOut => {
                let _ = process.finish();
                complaints.push(timeout_warning(
                    plugin.name.as_str(),
                    process.timeout_secs(),
                ));
                return complaints;
            }
            LineRead::Closed => {
                let died = process.finish();
                complaints.push(child_failure(
                    plugin.name.as_str(),
                    "closed its output before the end terminator of the analyses answer",
                    died,
                ));
                return complaints;
            }
            LineRead::Io(reason) => {
                let died = process.finish();
                complaints.push(child_failure(
                    plugin.name.as_str(),
                    &format!("its output could not be read ({reason})"),
                    died,
                ));
                return complaints;
            }
        }
    }
}

/// The pinned warning of an `analyses` answer whose `names` is no array at
/// all (the key missing or a non-array value): the plugin declared nothing
/// usable, and the LIST is advisory so nothing else changes.
fn names_failure(plugin_name: &str) -> String {
    return format!(
        "analysis plugin {plugin_name} answered the analyses request without a names array"
    );
}

/// The pinned warning of an `analyses` answer that is not the `analyses`
/// event — a `table`, a `probe`, an unknown event or a line without one.
fn unexpected_answer(plugin_name: &str) -> String {
    return format!(
        "analysis plugin {plugin_name} answered the analyses request with an unexpected answer"
    );
}

/// Why [`plugin_proc::start`] could not start one configured plugin at all.
fn start_failure(plugin_name: &str, reason: StartError) -> String {
    return match reason {
        StartError::EmptyArgv => {
            format!("plugin {plugin_name} has no program to start (its argv is empty)")
        }
        StartError::Spawn(reason) => {
            format!("plugin {plugin_name} could not be started: {reason}")
        }
    };
}

/// The pinned timeout text: the CONFIGURED window in seconds
/// (`plugin-protocol.md`'s "kills a plugin after a configurable timeout").
fn timeout_warning(plugin_name: &str, secs: u64) -> String {
    return format!("plugin {plugin_name} timed out after {secs} s");
}

/// The pinned refusal of a plugin that answers the importer verb `probe`
/// instead of an analysis table (the shape Phase 4 pinned for its
/// importer-side refusals: the text lives in ONE place, the host and the test
/// cannot drift apart).
fn probe_refusal(plugin_name: &str) -> String {
    return format!("{plugin_name} is not an analysis plugin: it answered probe");
}

/// The pinned refusal of a line the plugin protocol does not define.
fn invalid_line(plugin_name: &str) -> String {
    return format!("invalid line from {plugin_name}");
}

/// A crashed or unreadable plugin child, in the `importer_host`'s
/// `plugin_child_failure` shape: the plugin named, what happened, what it wrote
/// on stderr, and the exit status when the OS had one.
fn child_failure(plugin_name: &str, what: &str, died: Summary) -> String {
    let mut text = format!("plugin {plugin_name} {what}");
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
    return text;
}

/// One wire line as a JSON object, [`None`] when it is not one.
fn parse_line(line: &str) -> Option<Value> {
    return match serde_json::from_str::<Value>(line) {
        Ok(held) => Some(held),
        Err(_reason) => None,
    };
}

/// The `event` name of a plugin line, [`None`] when the line carries none.
fn event_of(held: &Value) -> Option<&str> {
    return match held.get("event") {
        None => None,
        Some(value) => value.as_str(),
    };
}

/// The `category` text of a request's transaction: the derived classification's
/// path, and [`UNKNOWN_LABEL`] when the view derived nothing (the same
/// spelling the `categories` analysis groups those transactions under).
fn category_text(classification: &Classification) -> String {
    return match classification {
        Classification::Category(path) => path.to_string(),
        Classification::Unknown => UNKNOWN_LABEL.to_string(),
    };
}

/// One view entry as the plugin protocol's transaction object: the doc
/// example's field set, `id` left out, and the amount as the stored INTEGER
/// minor units.
fn transaction_of_entry(entry: &view::Entry) -> Value {
    let mut held = Map::<String, Value>::new();
    held.insert(
        "date".to_string(),
        Value::String(entry.transaction.date.to_string()),
    );
    held.insert(
        "amount".to_string(),
        Value::from(entry.transaction.money.amount),
    );
    held.insert(
        "currency".to_string(),
        Value::String(entry.transaction.money.currency.to_string()),
    );
    held.insert(
        "description".to_string(),
        Value::String(entry.transaction.description.to_string()),
    );
    held.insert(
        "counterparty".to_string(),
        Value::String(entry.transaction.counterparty.to_string()),
    );
    held.insert(
        "source".to_string(),
        Value::String(entry.transaction.source.to_string()),
    );
    held.insert(
        "category".to_string(),
        Value::String(category_text(&entry.category)),
    );
    return Value::Object(held);
}

/// The `{"parent":…,"name":…}` pairs of the request, in the tree's pre-order:
/// every root in file order followed by its subtree (see
/// [`analyse_request_line`]'s note; the doc example shows exactly that shape).
fn categories_of(tree: &category::Tree) -> Vec<Value> {
    let mut found = Vec::<Value>::new();
    for root in category::roots(tree).iter() {
        push_category(tree, root, &String::new(), &mut found);
    }
    return found;
}

/// Append the node `name` (child of `parent`, empty for a root) and then its
/// children, in the tree's file order. A `Tree` cannot hold a cycle
/// ([`category::from_csv`] rejects one), so this walk terminates.
fn push_category(tree: &category::Tree, name: &str, parent: &str, found: &mut Vec<Value>) {
    let mut held = Map::<String, Value>::new();
    held.insert("parent".to_string(), Value::String(parent.to_string()));
    held.insert("name".to_string(), Value::String(name.to_string()));
    found.push(Value::Object(held));
    for child in category::children(tree, name).iter() {
        push_category(tree, child, name, found);
    }
}

/// The kind a column name implies when the plugin did not name one (user
/// decision D-D) — the EXACT table `doc/architecture/plugin-protocol.md` now
/// pins: money columns by their amount words, counts by their count words, the
/// canonical date column by its name, everything else as text.
fn inferred_kind(name: &str) -> Kind {
    return match name {
        "amount" | "income" | "expense" | "net" | "balance" => Kind::Money,
        "count" | "transactions" => Kind::Count,
        "date" => Kind::Date,
        _other => Kind::Text,
    };
}

/// A `money` / `count` cell as an INTEGER number of minor units. A number that
/// is not an integer (a float, however it is spelled) is the pinned "is not an
/// integer" case, named apart from a cell of the wrong JSON TYPE — a `1.5`
/// money cell must not read as if it were a text problem.
fn integer_of_cell(cell: &Value, column: &str, number: usize) -> Result<i64, String> {
    match cell.as_i64() {
        Some(value) => {
            return Ok(value);
        }
        None => {
            if cell.is_number() {
                return Err(format!("column {column} row {number} is not an integer"));
            }
            return Err(format!("column {column} row {number} is not a number"));
        }
    }
}

/// A `date` / `text` cell as a JSON string; the wrong JSON type is the typed
/// complaint that names the column and the row.
fn text_of_cell(cell: &Value, column: &str, number: usize) -> Result<String, String> {
    match cell.as_str() {
        Some(text) => {
            return Ok(text.to_string());
        }
        None => {
            return Err(format!("column {column} row {number} is not a string"));
        }
    }
}

/// Decode one cell against the kind its column declared: money and count are
/// INTEGER numbers, date and text are strings, and every wrong shape stays a
/// typed error naming the column and the row.
fn cell_of_json(cell: &Value, column: &Column, number: usize) -> Result<Cell, String> {
    match column.kind {
        Kind::Money => {
            let value = match integer_of_cell(cell, column.name.as_str(), number) {
                Err(reason) => {
                    return Err(reason);
                }
                Ok(value) => value,
            };
            return Ok(Cell::Money(value));
        }
        Kind::Count => {
            let value = match integer_of_cell(cell, column.name.as_str(), number) {
                Err(reason) => {
                    return Err(reason);
                }
                Ok(value) => value,
            };
            return Ok(Cell::Count(value));
        }
        Kind::Date => {
            let text = match text_of_cell(cell, column.name.as_str(), number) {
                Err(reason) => {
                    return Err(reason);
                }
                Ok(text) => text,
            };
            return Ok(Cell::Date(text));
        }
        Kind::Text => {
            let text = match text_of_cell(cell, column.name.as_str(), number) {
                Err(reason) => {
                    return Err(reason);
                }
                Ok(text) => text,
            };
            return Ok(Cell::Text(text));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::technical::analyse_categories;
    use crate::technical::analyse_stats;
    use std::time::Instant;

    /// The module-private scratch parent of this module's tests (the shared
    /// parent was removed in Phase 3 because it caused flakes).
    const SCRATCH_PARENT: &str = "test-scratch-analysis-host";

    /// The scratch ROOT of one test PROCESS: `test-scratch-analysis-host
    /// /p<process id>`. The module-private parent alone is NOT collision-
    /// proof: `cargo test` runs the test binary with the PACKAGE directory as
    /// its working directory, so TWO concurrent `cargo test` runs of this
    /// workspace (GitHub issue #11) read and write the SAME scratch store;
    /// the PROCESS ID segment is what no other run can name. It sits BELOW
    /// the module's own parent, so the module-private-parent rule and the
    /// hygiene gate both hold.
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
    const SCRATCH_CREATE_ATTEMPTS: u64 = 5;

    /// Milliseconds [`create_scratch_dir`] waits before it retries.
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
            "cannot create the analysis host test scratch directory after {SCRATCH_CREATE_ATTEMPTS} attempts: {}",
            dir.display()
        );
    }

    /// A scratch store below `test-scratch-analysis-host/p<pid>/<name>`; the
    /// test removes it with [`remove_scratch`] before it finishes.
    fn make_store(name: &str) -> std::path::PathBuf {
        let store = scratch_root().join(name);
        create_scratch_dir(&store);
        return store;
    }

    /// Write `text` to `<store>/<rel>`, creating the directory of `rel` (the
    /// `rules/` subdirectory) first.
    fn write_file(store: &std::path::PathBuf, rel: &str, text: &str) {
        let path = store.join(rel);
        match path.parent() {
            None => {}
            Some(parent) => match std::fs::create_dir_all(parent) {
                Err(reason) => {
                    panic!("cannot create an analysis host fixture directory: {reason}");
                }
                Ok(_) => {}
            },
        }
        match std::fs::write(&path, text) {
            Err(reason) => {
                panic!("cannot write an analysis host fixture: {reason}");
            }
            Ok(_) => {}
        }
    }

    /// Remove the scratch store and, once the last test of this module
    /// finished, the module's own parent (a failure there is ignored — other
    /// tests of this module may still be running).
    fn remove_scratch(store: std::path::PathBuf) {
        for name in [
            "transactions.csv",
            "overrides.csv",
            "annotations.csv",
            "categories.csv",
            "phin.toml",
            "an",
            "rules/10-built-in.rules",
        ] {
            match std::fs::remove_file(&store.join(name)) {
                Err(_) => {}
                Ok(_) => {}
            }
        }
        match std::fs::remove_dir(&store.join("rules")) {
            Err(_) => {}
            Ok(_) => {}
        }
        match std::fs::remove_dir(&store) {
            Err(_) => {}
            Ok(_) => {}
        }
        // The process segment first, then the module's own EMPTY parent:
        // both best effort (a sibling test of this module may still be
        // inside them, so the removal is simply REFUSED).
        match std::fs::remove_dir(scratch_root()) {
            Err(_) => {}
            Ok(_) => {}
        }
        match std::fs::remove_dir(std::path::PathBuf::from(SCRATCH_PARENT)) {
            Err(_) => {}
            Ok(_) => {}
        }
    }

    /// The verbatim text of `testdata/rules/sample.rules` — the fixture store
    /// is the SAME store T2/T3/T4 built, so the parity test compares against
    /// the same 22 transactions the other analyses read.
    const FIXTURE_SAMPLE_RULES_TEXT: &str = r#"# Phin sample rules -- one rule per line: pattern -> category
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

    /// The verbatim text of `testdata/categories.csv`.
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

    /// The verbatim text of `testdata/transactions.csv`.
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

    /// The fixture store of `testdata/` (the SAME store T2/T3/T4 use).
    fn fill_fixture_store(store: &std::path::PathBuf) {
        write_file(store, "transactions.csv", FIXTURE_TRANSACTIONS_TEXT);
        write_file(store, "rules/10-built-in.rules", FIXTURE_SAMPLE_RULES_TEXT);
        write_file(store, "categories.csv", FIXTURE_CATEGORIES_TEXT);
    }

    /// The directory of the TEST-ONLY fixture scripts (`core/tests/fixtures`),
    /// found the way the importer host's fake-plugin tests find theirs.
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
                        "analysis_host tests cannot find tests/fixtures relative to the test's working directory"
                    );
                }
                Some(parent) => {
                    dir = parent.to_path_buf();
                }
            }
        }
    }

    /// The argv of the fake analysis plugin in one behavior mode: `python3
    /// core/tests/fixtures/fake_analysis.py <mode> [extra…]`, mirroring the
    /// importer host's `fake_plugin_argv`.
    fn fake_plugin_argv(mode: &str, extra: &Vec<String>) -> Vec<String> {
        let mut argv: Vec<String> = Vec::new();
        argv.push("python3".to_string());
        argv.push(
            find_fixture_dir()
                .join("fake_analysis.py")
                .to_string_lossy()
                .to_string(),
        );
        argv.push(mode.to_string());
        for one in extra {
            argv.push(one.to_string());
        }
        return argv;
    }

    /// A plugin running the fake fixture in one mode under one name.
    fn fake_plugin(mode: &str, name: &str, timeout_secs: u64) -> AnalysisPlugin {
        return AnalysisPlugin {
            argv: fake_plugin_argv(mode, &Vec::new()),
            name: name.to_string(),
            timeout_secs,
        };
    }

    /// The `doc/architecture/plugin-protocol.md` text, with the two path
    /// candidates `proto`'s own reader uses (workspace root, then `core/`).
    /// The FIRST core-side reader of a doc other than the core protocol: the
    /// consolidation rule of Phase 3 concerns the CORE-PROTOCOL reader inside
    /// `proto`, and this one reads a different file for a different contract.
    fn read_plugin_protocol_doc() -> String {
        match std::fs::read_to_string("doc/architecture/plugin-protocol.md") {
            Ok(text) => {
                return text;
            }
            Err(_) => match std::fs::read_to_string("../doc/architecture/plugin-protocol.md") {
                Ok(text) => {
                    return text;
                }
                Err(reason) => {
                    panic!(
                        "cannot open doc/architecture/plugin-protocol.md from the core package directory or from the workspace root: {reason}"
                    );
                }
            },
        }
    }

    /// The lines of the fenced block that follows the FIRST doc line containing
    /// `marker` — the reading `proto::codec::fenced_block_after` does for the
    /// core protocol doc (a `#[cfg(test)]` item of `proto` that core tests
    /// cannot reach, decision 36).
    fn fenced_block_after(text: &str, marker: &str) -> Vec<String> {
        let mut block = Vec::<String>::new();
        let mut seen_marker = false;
        let mut inside_fence = false;
        for line in text.lines() {
            if !seen_marker {
                if line.contains(marker) {
                    seen_marker = true;
                }
                continue;
            }
            if line.starts_with("```") {
                if inside_fence {
                    return block;
                }
                inside_fence = true;
                continue;
            }
            if inside_fence {
                block.push(line.to_string());
            }
        }
        return block;
    }

    /// The key names of a JSON object, sorted for a set comparison.
    fn keys_of(held: &Value) -> Vec<String> {
        let mut found = Vec::<String>::new();
        match held.as_object() {
            None => {}
            Some(object) => {
                for key in object.keys() {
                    found.push(key.to_string());
                }
            }
        }
        found.sort();
        return found;
    }

    #[test]
    fn plugin_table_equals_the_builtin_table() {
        // PLAN 5.5's PARITY GATE, the centrepiece of this task: an analysis
        // plugin that re-emits the three biggest spendings it was asked for
        // produces EXACTLY the table the built-in analysis produced — full
        // `Table` equality, so the table name, the column kinds and the cell
        // kinds (INTEGER minor units, never a float) all have to match.
        let store = make_store("parity");
        fill_fixture_store(&store);
        let view = crate::technical::view::read_view(&store);
        let (tree, complaints) = analyse_categories::category_tree_at(&store);
        assert!(
            complaints.is_empty(),
            "the fixture tree reads cleanly: {complaints:?}"
        );
        let built_in = analyse_stats::biggest_spendings(&view.entries, Some(2024), 3);

        let plugins = vec![fake_plugin("biggest-spendings", "./fake-biggest", 30)];
        let names = vec![analyse_stats::NAME_BIGGEST.to_string()];
        let (tables, warnings) =
            run_plugin_analyses(&plugins, &names, &view.entries, &tree, Some(2024));
        assert!(warnings.is_empty(), "the parity run is clean: {warnings:?}");
        assert!(
            tables.len() == 1,
            "one table from one plugin: {:?}",
            tables.len()
        );
        assert_eq!(
            tables[0], built_in,
            "the plugin's table must equal the built-in table, cell for cell"
        );
        // Pinned for the reader: the three rows the parity test decided on —
        // hand-computed magnitudes 123456 > 12990 > 8990 of the fixture year.
        assert_eq!(built_in.rows.len(), 3);
        assert_eq!(built_in.rows[0][2], Cell::Money(-123456));
        assert_eq!(built_in.rows[1][2], Cell::Money(-12990));
        assert_eq!(built_in.rows[2][2], Cell::Money(-8990));
        remove_scratch(store);
    }

    #[test]
    fn plugin_error_is_a_warning_and_builtins_still_run() {
        // Plan item 5.5's "a plugin failure is never fatal": the plugin that
        // answers an `error` event becomes ONE warning naming it and the text
        // it reported, hands back NO table, and the plugin behind it still runs.
        let store = make_store("error_warning");
        fill_fixture_store(&store);
        let view = crate::technical::view::read_view(&store);
        let (tree, complaints) = analyse_categories::category_tree_at(&store);
        assert!(
            complaints.is_empty(),
            "the fixture tree reads cleanly: {complaints:?}"
        );

        let plugins = vec![
            fake_plugin("error-after-request", "./fake-errors", 30),
            fake_plugin("biggest-spendings", "./fake-biggest", 30),
        ];
        let names = vec![analyse_stats::NAME_BIGGEST.to_string()];
        let (tables, warnings) =
            run_plugin_analyses(&plugins, &names, &view.entries, &tree, Some(2024));
        assert!(
            warnings.len() == 1,
            "exactly one warning, from the failing plugin: {warnings:?}"
        );
        assert!(
            warnings[0]
                == "analysis plugin ./fake-errors reported: the fixture analysis cannot run",
            "the pinned text, verbatim: [{}]",
            warnings[0]
        );
        assert!(
            tables.len() == 1,
            "the healthy plugin still handed its table in: {:?}",
            tables.len()
        );
        remove_scratch(store);
    }

    #[test]
    fn crashing_plugin_is_named_and_its_stderr_shown() {
        // The Phase-4 text style: the plugin is NAMED, and its own stderr —
        // which the pumps have been draining since the child was born — rides
        // along ("the plugin wrote on stderr:"), plus the exit status.
        let store = make_store("crash_warning");
        fill_fixture_store(&store);
        let view = crate::technical::view::read_view(&store);
        let (tree, complaints) = analyse_categories::category_tree_at(&store);
        assert!(
            complaints.is_empty(),
            "the fixture tree reads cleanly: {complaints:?}"
        );

        let plugins = vec![fake_plugin("exit-after-request", "./fake-crash", 30)];
        let names = vec![analyse_stats::NAME_BIGGEST.to_string()];
        let (tables, warnings) =
            run_plugin_analyses(&plugins, &names, &view.entries, &tree, Some(2024));
        assert!(
            tables.is_empty(),
            "a crashing plugin hands nothing in: {:?}",
            tables.len()
        );
        assert!(warnings.len() == 1, "one warning: {warnings:?}");
        assert!(
            warnings[0].contains("./fake-crash"),
            "the warning names the plugin: {}",
            warnings[0]
        );
        assert!(
            warnings[0].contains("the plugin wrote on stderr:"),
            "the warning shows the stderr text: {}",
            warnings[0]
        );
        assert!(
            warnings[0].contains("fake analysis is leaving early"),
            "and it shows what it wrote: {}",
            warnings[0]
        );
        assert!(
            warnings[0].contains("exit status"),
            "and the exit status: {}",
            warnings[0]
        );
        remove_scratch(store);
    }

    #[test]
    fn slow_plugin_hits_the_total_budget() {
        // The one window of `plugin_proc` reaches the analysis host too: the
        // warning names the CONFIGURED window, and the whole call — not just
        // one read — is bounded by it.
        let store = make_store("slow_plugin");
        fill_fixture_store(&store);
        let view = crate::technical::view::read_view(&store);
        let (tree, complaints) = analyse_categories::category_tree_at(&store);
        assert!(
            complaints.is_empty(),
            "the fixture tree reads cleanly: {complaints:?}"
        );

        let plugins = vec![fake_plugin("no-answer", "./fake-slow", 1)];
        let names = vec![analyse_stats::NAME_BIGGEST.to_string()];
        let started = Instant::now();
        let (tables, warnings) =
            run_plugin_analyses(&plugins, &names, &view.entries, &tree, Some(2024));
        let elapsed = started.elapsed();
        assert!(
            tables.is_empty(),
            "a killed plugin hands nothing in: {:?}",
            tables.len()
        );
        assert!(warnings.len() == 1, "one warning: {warnings:?}");
        assert!(
            warnings[0].contains("timed out after 1 s"),
            "the timeout names the configured window: {}",
            warnings[0]
        );
        assert!(
            elapsed.as_secs() < 10,
            "the whole run stayed inside the plugin's window, it took {} s",
            elapsed.as_secs_f64().to_string()
        );
        remove_scratch(store);
    }

    #[test]
    fn analyses_lister_collects_declared_names() {
        // The new listing pass (issue #14): a plugin that answers the
        // `analyses` request with its names and the `end` terminator hands
        // back exactly those names, in the ORDER it declared them, and a
        // clean answer warns nothing. No store is needed: listing never
        // touches the dataset.
        let plugins = vec![fake_plugin("analyses-answer", "./fake-declares", 30)];
        let (names, warnings) = list_plugin_analyses(&plugins);
        assert!(
            warnings.is_empty(),
            "a clean declaration warns nothing: {warnings:?}"
        );
        assert_eq!(
            names,
            vec!["fake-alpha".to_string(), "fake-beta".to_string()],
            "the declared names ride in the plugin's own declaration order"
        );
    }

    #[test]
    fn analyses_lister_warns_on_error_answer_and_continues() {
        // An old or broken plugin answers the listing request with an
        // `error` (shipped behaviour: `unknown-command`): ONE warning
        // naming it, and the plugin behind it still gets its turn.
        let plugins = vec![
            fake_plugin("analyses-error", "./fake-errors", 30),
            fake_plugin("analyses-answer", "./fake-declares", 30),
        ];
        let (names, warnings) = list_plugin_analyses(&plugins);
        assert!(
            warnings.len() == 1,
            "exactly one warning, from the erroring plugin: {warnings:?}"
        );
        assert!(
            warnings[0].contains("./fake-errors"),
            "the warning names the plugin: {}",
            warnings[0]
        );
        assert_eq!(
            names,
            vec!["fake-alpha".to_string(), "fake-beta".to_string()],
            "the plugin behind the error still declared its names"
        );
    }

    #[test]
    fn analyses_lister_treats_unexpected_answer_as_warning() {
        // A `table` line in answer to the listing request is not part of
        // this contract: the child is finished, the plugin declared
        // nothing, and the warning names it once.
        let plugins = vec![fake_plugin("analyses-table", "./fake-table", 30)];
        let (names, warnings) = list_plugin_analyses(&plugins);
        assert!(
            names.is_empty(),
            "an unexpected answer declares nothing: {names:?}"
        );
        assert!(warnings.len() == 1, "one warning: {warnings:?}");
        assert!(
            warnings[0].contains("./fake-table"),
            "the warning names the plugin: {}",
            warnings[0]
        );
    }

    #[test]
    fn request_line_carries_the_documented_shape() {
        // The amended doc stays TRUE: the request the host builds has the same
        // SET of top-level keys and the same transaction keys as the doc
        // example `plugin-analyse-request`. (Key ORDER cannot be asserted: the
        // repo writes `serde_json` maps without `preserve_order`, i.e. in
        // lexicographic order.)
        let store = make_store("doc_shape");
        fill_fixture_store(&store);
        let view = crate::technical::view::read_view(&store);
        let (tree, complaints) = analyse_categories::category_tree_at(&store);
        assert!(
            complaints.is_empty(),
            "the fixture tree reads cleanly: {complaints:?}"
        );

        let block = fenced_block_after(
            &read_plugin_protocol_doc(),
            "<!-- test-example id=plugin-analyse-request -->",
        );
        assert!(
            block.len() == 1,
            "the request example is one JSON line, got {block:?}"
        );
        let doc_line = match parse_line(&block[0]) {
            None => {
                panic!("the doc example is not a JSON object: {:?}", block[0]);
            }
            Some(held) => held,
        };
        let built = match parse_line(&analyse_request_line(
            "biggest-spendings",
            &view.entries,
            &tree,
            Some(2024),
        )) {
            None => {
                panic!("the request line the host builds must be one JSON object");
            }
            Some(held) => held,
        };
        let doc_keys = keys_of(&doc_line);
        let built_keys = keys_of(&built);
        assert_eq!(
            built_keys, doc_keys,
            "the request carries exactly the doc example's top-level keys"
        );
        let doc_transaction = match doc_line.get("transactions").and_then(Value::as_array) {
            None => {
                panic!("the doc example carries a transactions array");
            }
            Some(rows) => {
                assert!(
                    rows.len() == 1,
                    "the doc example shows one transaction, got {}",
                    rows.len().to_string()
                );
                rows[0].clone()
            }
        };
        let built_transaction = match built.get("transactions").and_then(Value::as_array) {
            None => {
                panic!("the built request carries a transactions array");
            }
            Some(rows) => {
                assert!(
                    rows.len() == 22,
                    "the full dataset goes out, got {} rows",
                    rows.len().to_string()
                );
                rows[0].clone()
            }
        };
        assert_eq!(
            keys_of(&built_transaction),
            keys_of(&doc_transaction),
            "the transaction object carries exactly the doc example's fields"
        );
        assert_eq!(
            keys_of(&built.get("categories").unwrap().as_array().unwrap()[0]),
            keys_of(&doc_line.get("categories").unwrap().as_array().unwrap()[0]),
            "the category objects carry exactly the doc example's fields"
        );
        // The `year` is the number that was asked for, and `null` when the
        // caller asked for the whole dataset.
        assert_eq!(built.get("year"), Some(&Value::from(2024i64)));
        let without_year = parse_line(&analyse_request_line(
            "biggest-spendings",
            &view.entries,
            &tree,
            None,
        ))
        .unwrap();
        assert_eq!(without_year.get("year"), Some(&Value::Null));
        remove_scratch(store);
    }

    #[test]
    fn column_types_absent_is_inferred_by_name() {
        // User decision D-D: a plugin that names no types gets them inferred
        // from the column names — `date` -> date, anything unrecognised ->
        // text, `amount` -> money.
        let store = make_store("inference");
        fill_fixture_store(&store);
        let view = crate::technical::view::read_view(&store);
        let (tree, complaints) = analyse_categories::category_tree_at(&store);
        assert!(
            complaints.is_empty(),
            "the fixture tree reads cleanly: {complaints:?}"
        );

        let plugins = vec![fake_plugin("no-column-types", "./fake-inferred", 30)];
        let names = vec![analyse_stats::NAME_BIGGEST.to_string()];
        let (tables, warnings) =
            run_plugin_analyses(&plugins, &names, &view.entries, &tree, Some(2024));
        assert!(
            warnings.is_empty(),
            "a type-less answer is a table, not a complaint: {warnings:?}"
        );
        assert!(tables.len() == 1, "one table: {:?}", tables.len());
        let kinds: Vec<Kind> = tables[0].columns.iter().map(|column| column.kind).collect();
        assert!(
            kinds == [Kind::Date, Kind::Text, Kind::Money],
            "the inferred kinds: {kinds:?}"
        );
        // The amount stayed an INTEGER minor unit, not a float or a string.
        assert_eq!(tables[0].rows[0][2], Cell::Money(-123456));
        remove_scratch(store);
    }

    #[test]
    fn column_types_wrong_length_is_typed() {
        // A plugin that lies about its table is reported, never guessed around.
        let three_columns =
            r#"{"name":"t","columns":["a","b","c"],"column_types":["money","text"],"rows":[]}"#;
        let held = parse_line(three_columns);
        if held.is_none() {
            panic!("the test's own JSON must parse");
        }
        match table_of_json(&held.unwrap()) {
            Ok(decoded) => {
                assert!(
                    false,
                    "a 3-column table with 2 column_types must be refused, got {decoded:?}"
                );
            }
            Err(reason) => {
                assert!(
                    reason.contains("column_types"),
                    "the complaint names the mismatch: {reason}"
                );
                assert!(reason.contains("2"), "and says how many: {reason}");
            }
        }
        let text_under_money = r#"{"name":"t","columns":["amount"],"column_types":["money"],"rows":[["minus twelve"]]}"#;
        let held = parse_line(text_under_money);
        if held.is_none() {
            panic!("the test's own JSON must parse");
        }
        match table_of_json(&held.unwrap()) {
            Ok(decoded) => {
                assert!(
                    false,
                    "a text cell under a money column must be refused, got {decoded:?}"
                );
            }
            Err(reason) => {
                assert!(
                    reason.contains("amount"),
                    "the complaint names the column: {reason}"
                );
            }
        }
        let float_under_money =
            r#"{"name":"t","columns":["amount"],"column_types":["money"],"rows":[[-1234.56]]}"#;
        let held = parse_line(float_under_money);
        if held.is_none() {
            panic!("the test's own JSON must parse");
        }
        match table_of_json(&held.unwrap()) {
            Ok(decoded) => {
                assert!(
                    false,
                    "a float under a money column must be refused, got {decoded:?}"
                );
            }
            Err(reason) => {
                assert!(
                    reason.contains("is not an integer"),
                    "the pinned non-integer text: {reason}"
                );
            }
        }
        let short_row = r#"{"name":"t","columns":["amount","date"],"column_types":["money","date"],"rows":[[-1]]}"#;
        let held = parse_line(short_row);
        if held.is_none() {
            panic!("the test's own JSON must parse");
        }
        match table_of_json(&held.unwrap()) {
            Ok(decoded) => {
                assert!(false, "a short row must be refused, got {decoded:?}");
            }
            Err(reason) => {
                assert!(
                    reason == "row 0 has 1 cells, 2 expected",
                    "the pinned length text: {reason}"
                );
            }
        }
    }

    #[test]
    fn analysis_plugins_key_is_read_and_checked_like_plugins() {
        // Decision D-C: the NEW key follows the `plugins` key's rules, the
        // executable-bit check of upstream issue #2 included (decision 29).
        let dir = make_store("config_key");
        write_file(&dir, "phin.toml", "analysis_plugins = [\"./an\", 3]\n");
        let (plugins, issues) = analysis_plugins_from_config(&dir);
        assert!(
            plugins.is_empty(),
            "a malformed list hands out NO plugin: {:?}",
            plugins.len()
        );
        assert!(
            issues
                == [ConfigIssue::PluginsNotStrings(
                    "analysis_plugins entry 1 is not a string".to_string()
                )],
            "the typed complaint names the KEY and the entry: {issues:?}"
        );

        // The OTHER half of the same rule: a key that is not an array at all.
        write_file(&dir, "phin.toml", "analysis_plugins = 3\n");
        let (plugins, issues) = analysis_plugins_from_config(&dir);
        assert!(
            plugins.is_empty(),
            "a non-array key hands out NO plugin: {:?}",
            plugins.len()
        );
        assert!(
            issues
                == [ConfigIssue::PluginsNotStrings(
                    "analysis_plugins is not an array of executable path strings".to_string()
                )],
            "the complaint names the KEY, not the entry: {issues:?}"
        );

        // The 0o644 file: there, but not runnable. Typed, and no plugin.
        write_file(&dir, "an", "#!/usr/bin/env python3\n");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            match std::fs::set_permissions(dir.join("an"), std::fs::Permissions::from_mode(0o644)) {
                Err(reason) => {
                    panic!("cannot pin the scratch analysis plugin at 0o644: {reason}");
                }
                Ok(_) => {}
            }
            write_file(&dir, "phin.toml", "analysis_plugins = [\"./an\"]\n");
            let (plugins, issues) = analysis_plugins_from_config(&dir);
            assert!(
                plugins.is_empty(),
                "a non-executable entry hands out NO plugin: {:?}",
                plugins.len()
            );
            assert!(
                issues == [ConfigIssue::PluginNotExecutable("./an".to_string())],
                "the issue-#2 complaint is the typed PluginNotExecutable naming the CONFIGURED path: {issues:?}"
            );
        }

        // The 0o755 file: one argv element, the resolved path, and the
        // CONFIGURED string as the name.
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            match std::fs::set_permissions(dir.join("an"), std::fs::Permissions::from_mode(0o755)) {
                Err(reason) => {
                    panic!("cannot pin the scratch analysis plugin at 0o755: {reason}");
                }
                Ok(_) => {}
            }
            let (plugins, issues) = analysis_plugins_from_config(&dir);
            assert!(issues.is_empty(), "a 0o755 entry is clean: {issues:?}");
            assert!(
                plugins.len() == 1,
                "one configured analysis plugin: {:?}",
                plugins.len()
            );
            assert!(
                plugins[0].argv.len() == 1,
                "one argv element, the executable path: {:?}",
                plugins[0].argv
            );
            assert!(
                plugins[0].argv[0] == dir.join("./an").to_string_lossy().to_string(),
                "a RELATIVE entry resolves against the DATA DIRECTORY: {}",
                plugins[0].argv[0]
            );
            assert!(
                plugins[0].name == "./an".to_string(),
                "the name is the configured string: {:?}",
                plugins[0].name
            );
            assert!(
                plugins[0].timeout_secs == DEFAULT_ANALYSIS_TIMEOUT_SECS,
                "the wired window is the documented default: {}",
                plugins[0].timeout_secs.to_string()
            );
        }
        assert!(
            DEFAULT_ANALYSIS_TIMEOUT_SECS == 60,
            "the analysis plugin timeout default is 60 s, got {DEFAULT_ANALYSIS_TIMEOUT_SECS}"
        );
        remove_scratch(dir);
    }

    #[test]
    fn json_of_table_and_table_of_json_round_trip() {
        // The codec is an exact inverse pair: every `Kind` survives the trip,
        // and money stays an `i64` of minor units — no float ever appears in
        // the JSON text of a money cell.
        let mut built = result::table(
            "all four kinds",
            &[
                ("date", Kind::Date),
                ("category", Kind::Text),
                ("transactions", Kind::Count),
                ("net", Kind::Money),
            ],
        );
        let row = vec![
            Cell::Date("2024-01-24".to_string()),
            Cell::Text("food:supermarket".to_string()),
            Cell::Count(3),
            Cell::Money(-123456),
        ];
        match add_row(&mut built, row) {
            Ok(()) => {}
            Err(reason) => {
                panic!("the test's own row must fit its table: {reason:?}");
            }
        }
        let encoded = json_of_table(&built);
        let text = encoded.to_string();
        assert!(
            text.contains("-123456"),
            "the money value is THERE in the JSON text, as the stored minor units: {text}"
        );
        assert!(
            text.contains("\"column_types\":[\"date\",\"text\",\"count\",\"money\"]"),
            "the encode always names the types: {text}"
        );
        assert!(
            encoded.get("rows").unwrap().as_array().unwrap()[0][3].is_i64(),
            "the money cell is a JSON INTEGER, never a float: {text}"
        );
        assert!(
            !encoded.get("rows").unwrap().as_array().unwrap()[0][3].is_f64(),
            "no float in a money position: {text}"
        );
        let decoded = match table_of_json(&encoded) {
            Ok(decoded) => decoded,
            Err(reason) => {
                panic!("the encode must decode back: {reason}");
            }
        };
        assert_eq!(decoded, built, "the round trip is loss-free");
    }

    #[test]
    fn the_table_codec_round_trip_is_byte_identical() {
        // Phase 6 plan 6.1a (T1): the interface decodes the `analyze` payload of
        // the wire back into tables, so it relies on [`table_of_json`] being the
        // EXACT inverse of [`json_of_table`] — a claim the loss-free-value test
        // above does not make, because only the JSON TEXT of the two encodings
        // compares here: a column type that drifted, or a money cell that crossed
        // as a float, would show the user a wrong number in a rendered table.
        let mut built = result::table(
            "every kind, both extremes",
            &[
                ("date", Kind::Date),
                ("category", Kind::Text),
                ("transactions", Kind::Count),
                ("net", Kind::Money),
            ],
        );
        let row = vec![
            Cell::Date("2024-01-24".to_string()),
            Cell::Text("food:supermarket".to_string()),
            Cell::Count(i64::MIN),
            Cell::Money(i64::MIN),
        ];
        match add_row(&mut built, row) {
            Ok(()) => {}
            Err(reason) => {
                panic!("the test's own row must fit its table: {reason:?}");
            }
        }
        // Every kind, both extremes of `i64` included: the money and the count
        // cross as INTEGER minor units, so the text of the two encodings agrees.
        let written = json_of_table(&built).to_string();
        let decoded = match table_of_json(&json_of_table(&built)) {
            Err(reason) => {
                panic!("the encode must decode back: {reason}");
            }
            Ok(decoded) => decoded,
        };
        let again = json_of_table(&decoded).to_string();
        assert_eq!(
            written, again,
            "the second encoding is byte-identical to the first"
        );
        // The empty case, the other shape the `analyze` payload can carry.
        let empty = result::table("no rows", &[("amount", Kind::Money)]);
        assert_eq!(
            json_of_table(&empty).to_string(),
            json_of_table(&table_of_json(&json_of_table(&empty)).unwrap()).to_string(),
            "a header-only table survives the round trip"
        );
    }

    #[test]
    fn a_plugin_that_answers_probe_is_refused_by_name() {
        // The pinned edge case of this task: `probe` is an IMPORTER verb, and a
        // plugin answering it is not an analysis plugin. The refusal text is
        // the pinned literal of the brief, held by ONE function so the host
        // and the test cannot drift apart.
        let store = make_store("probe_refusal");
        fill_fixture_store(&store);
        let view = crate::technical::view::read_view(&store);
        let (tree, complaints) = analyse_categories::category_tree_at(&store);
        assert!(
            complaints.is_empty(),
            "the fixture tree reads cleanly: {complaints:?}"
        );

        let plugins = vec![fake_plugin("probe-answer", "./fake-importer", 30)];
        let names = vec![analyse_stats::NAME_BIGGEST.to_string()];
        let (tables, warnings) =
            run_plugin_analyses(&plugins, &names, &view.entries, &tree, Some(2024));
        assert!(
            tables.is_empty(),
            "a plugin that answers probe hands nothing in: {:?}",
            tables.len()
        );
        assert!(warnings.len() == 1, "one warning: {warnings:?}");
        assert!(
            warnings[0] == "./fake-importer is not an analysis plugin: it answered probe",
            "the pinned refusal, verbatim: [{}]",
            warnings[0]
        );
        remove_scratch(store);
    }

    #[test]
    fn an_empty_request_list_starts_no_process_and_declines_are_quiet() {
        // Decision 22's other half: a plugin that answers `end` with no table
        // DECLINES SILENTLY — no table, no warning — and an empty name list
        // never starts a process at all (the fixture's `no-answer` mode would
        // sleep for half a minute if one did).
        let store = make_store("quiet_decline");
        fill_fixture_store(&store);
        let view = crate::technical::view::read_view(&store);
        let (tree, complaints) = analyse_categories::category_tree_at(&store);
        assert!(
            complaints.is_empty(),
            "the fixture tree reads cleanly: {complaints:?}"
        );

        let started = Instant::now();
        let (tables, warnings) = run_plugin_analyses(
            &[fake_plugin("no-answer", "./fake-must-not-start", 1)],
            &Vec::<String>::new(),
            &view.entries,
            &tree,
            Some(2024),
        );
        assert!(
            tables.is_empty() && warnings.is_empty(),
            "no name means no request and no process: {:?} {:?}",
            tables.len(),
            warnings
        );
        assert!(
            started.elapsed().as_secs() < 2,
            "no process was started for an empty request list"
        );

        let names = vec![
            analyse_categories::NAME.to_string(),
            analyse_stats::NAME_BIGGEST.to_string(),
        ];
        let (tables, warnings) = run_plugin_analyses(
            &[fake_plugin("biggest-spendings", "./fake-biggest", 30)],
            &names,
            &view.entries,
            &tree,
            Some(2024),
        );
        assert!(
            warnings.is_empty(),
            "a silent decline is not a failure: {warnings:?}"
        );
        assert!(
            tables.len() == 1,
            "the asked name it CAN answer is answered, the other declines: {:?}",
            tables.len()
        );
        remove_scratch(store);
    }
}
