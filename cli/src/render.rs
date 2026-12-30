//! The event renderer of the interfaces — plan item 6.1a, the display half of
//! `doc/architecture/core-protocol.md` ("Events").
//!
//! [`render_event`] turns one typed [`proto::event::Event`] into the text a
//! human reads, and NOTHING else: no socket, no file, no clock, no terminal
//! control codes. That is what lets the CLI (6.1b), the plain-terminal TUI
//! (6.4) and the GUI's model (6.5) share it — planning decision D4 and
//! `doc/implementation/plan.md:297` ("the TUI reuses the CLI event renderer") —
//! and it is why the function returns a [`String`] instead of printing.
//!
//! The shapes are pinned to the wire fields of the doc's own examples, one line
//! per event:
//!
//! * `hello <session> protocol <v>` — the session id and the protocol version
//!   the daemon speaks; the echoed nonce is not shown, because the interface
//!   checked it against the lock file and the user never asked for it.
//! * `progress [<cmd> ]<done>/<total>[ <file>]` — the `file` only when the
//!   command processes files and only when it says one: an absent OR an empty
//!   name adds no separator, so the line never ends in a space.
//! * `progress <cmd> <done>/<total> MiB <file>` — the shape of a byte-counted
//!   phase (`unit == Some("bytes")`, issue #21, D3-A): the two counters are
//!   divided by 1,048,576 and ROUNDED DOWN, and the unit `MiB` appears once
//!   after them — `progress analyze 211/470 MiB model.safetensors`.
//! * `log [<level>] <text>`
//! * `error [<code>] <text>` — the code in brackets; the `cmd` the event names
//!   is NOT shown, because the pinned example is `error [unknown-command]
//!   unknown command: frob` and its `cmd` adds nothing a user can act on.
//! * `cancelled [<cmd>]`
//! * `<cmd>: ` + the payload of a `result` event: `key=value` pairs joined by
//!   `; ` in the order the wire map keeps them (lexicographic without
//!   `preserve_order`, exactly as [`proto`] writes them).
//!
//! The one payload that is not a flat list of pairs is `analyze`'s: its
//! `tables` array is decoded back into typed tables by
//! [`core::technical::analysis_host::table_of_json`] and rendered by
//! [`core::technical::render::markdown`], so money is formatted exactly once by
//! [`core::domain::money::print_with_currency`] and never re-read from text
//! (planning decision 11). Every table is one indented block separated from the next by a blank
//! line; an `analyze` result with NO tables is the header line only, and a
//! payload that does not decode as a table is handed through as JSON text
//! instead of being guessed at — an unknown payload shape never panics.

use serde_json::Map;
use serde_json::Value;

use core::domain::result::Table;
use core::technical::analysis_host;
use core::technical::render as core_render;
use proto::event::ErrorReason;
use proto::event::Event;

/// The one text form of one event: what an interface prints for it.
///
/// The line is complete as it stands — NO trailing newline, which the caller
/// adds — except for the `analyze` result, whose tables are the blocks the
/// pinned spec draws below. Nothing here fails: an event whose payload is not
/// shaped as the doc says is still rendered, as text.
pub fn render_event(event: &Event) -> String {
    match event {
        // The nonce of a `hello` is not shown: it is the proof the listener is
        // our daemon, checked by the interface that read it from the lock file.
        Event::Hello(_nonce, session, version, _store) => {
            // The store identity token is NOT shown either: like the nonce, it
            // is the proof the listener is OUR daemon of THIS store, checked
            // by the interface that read it from the lock file (decision I5);
            // the failure that refuses a wrong token is a `SessionFailure`
            // text (`session.rs`), never a rendered `hello` line.
            return format!("hello {session} protocol {version}");
        }
        Event::Progress(cmd, done, total, file, unit) => {
            return render_progress(cmd, *done, *total, file, unit);
        }
        Event::Log(level, text) => {
            return render_log(level, text);
        }
        Event::Error(_cmd, reason, text) => {
            return render_error(reason, text);
        }
        Event::Cancelled(cmd) => {
            return render_cancelled(cmd);
        }
        Event::Result(cmd, payload) => {
            return render_result(cmd, payload);
        }
    }
}

/// `progress [<cmd> ]<done>/<total>[ <file>]`: the command running, how many
/// items are done of the promised total, and the file in hand when there is one.
///
/// The one unit the doc names (issue #21, D3-A) changes the counters, nothing
/// else: `unit == Some("bytes")` renders the byte pairs as INTEGER MiB (the
/// division by 1,048,576 rounds DOWN), the `MiB` once after the pair —
/// `progress analyze 211/470 MiB model.safetensors`. Any other `unit` — or no
/// unit at all — renders exactly as the item-counted shape always did, because
/// an unknown unit must still reach the user as numbers, never as a guess.
///
/// `pub` (T2) because the GUI's progress bar labels its fill with this exact
/// line — the second caller of the pinned shape, never a re-implementation.
pub fn render_progress(
    cmd: &str,
    done: i64,
    total: i64,
    file: &Option<String>,
    unit: &Option<String>,
) -> String {
    let mut line = String::from("progress ");
    if cmd.len() != 0 {
        line.push_str(cmd);
        line.push(' ');
    }
    match unit {
        Some(kind) if kind == "bytes" => {
            const MIB: i64 = 1_048_576;
            line.push_str(&format!("{}/{} MiB", done / MIB, total / MIB));
        }
        _other => {
            line.push_str(&format!("{done}/{total}"));
        }
    }
    if let Some(name) = file {
        // An empty name carries nothing to show, so it adds no separator either:
        // the line never ends in a space the user cannot see.
        if name.len() != 0 {
            line.push(' ');
            line.push_str(name);
        }
    }
    return line;
}

/// `log [<level>] <text>`, the level omitted when the event carries none.
fn render_log(level: &str, text: &str) -> String {
    if level.len() == 0 {
        return format!("log {text}");
    }
    return format!("log {level} {text}");
}

/// `error [<code>] <text>`: the code in brackets, exactly as the doc's example
/// reads (`error [unknown-command] unknown command: frob`). An error code the
/// doc does not name is carried verbatim by [`proto::event::ErrorReason::Other`],
/// so a newer core's code still reaches the user.
fn render_error(reason: &ErrorReason, text: &str) -> String {
    return format!("error [{}] {text}", proto::event::reason_name(reason));
}

/// `cancelled [<cmd>]`: the command whose partial result was discarded.
fn render_cancelled(cmd: &Option<String>) -> String {
    match cmd {
        None => {
            return "cancelled".to_string();
        }
        Some(name) => {
            return format!("cancelled {name}");
        }
    }
}

/// `<cmd>: ` plus the payload of a `result` event.
///
/// The payload keys are written in the map's own order, which without the
/// `preserve_order` feature of `serde_json` is lexicographic; the `tables` of an
/// `analyze` result are the exception, decoded and rendered as markdown blocks.
/// A payload key that is not a scalar (a nested object or array) is written as
/// its JSON text rather than being flattened or dropped.
fn render_result(cmd: &str, payload: &Map<String, Value>) -> String {
    // The nested `tables` array is decoded for `analyze` ONLY, as the plan
    // pins it: under another command the same key is an unknown payload key and
    // is written as a pair, and never rendered twice.
    let decoded = match cmd == "analyze" {
        false => None,
        true => tables_of(payload),
    };
    let mut pairs = Vec::<String>::new();
    for (key, value) in payload.iter() {
        // The `tables` of an `analyze` result are replaced by the table blocks;
        // the same key under another command is an unknown payload key and is
        // written as text, because the interface cannot tell what it means.
        if key == "tables" && cmd == "analyze" && decoded.is_some() {
            continue;
        }
        pairs.push(format!("{key}={}", value_text(value)));
    }
    let mut line = format!("{cmd}:");
    if pairs.len() != 0 {
        line.push_str(" ");
        line.push_str(&pairs.join("; "));
    }
    let tables = match decoded {
        None => Vec::<Table>::new(),
        Some(tables) => tables,
    };
    for table in tables.iter() {
        // One blank-line-separated block per table, every line of it indented
        // two spaces so the table stays visibly part of the event line.
        let mut block = String::new();
        for markdown_line in core_render::markdown(table).split('\n') {
            if markdown_line.len() == 0 {
                continue;
            }
            if block.len() != 0 {
                block.push('\n');
            }
            block.push_str("  ");
            block.push_str(markdown_line);
        }
        if block.len() == 0 {
            continue;
        }
        line.push('\n');
        line.push('\n');
        line.push_str(block.as_str());
    }
    return line;
}

/// The `tables` of an `analyze` result, decoded through the analysis host's own
/// inverse codec, [`None`] when the payload does not hold an array of tables
/// that all decode — in which case the payload is rendered generically instead
/// of guessing at a half-decoded table.
///
/// D20 (issue #16): the SAME decode is what `cli::assign` reuses for the
/// `unclassified` and `categories` tables of the listing verbs — hence `pub`;
/// the rendering rule that the nested `tables` array is decoded for `analyze`
/// only is untouched above.
pub fn tables_of(payload: &Map<String, Value>) -> Option<Vec<Table>> {
    let held = match payload.get("tables") {
        None => {
            return None;
        }
        Some(value) => value,
    };
    let rows = match held {
        Value::Array(rows) => rows,
        _other => {
            return None;
        }
    };
    let mut decoded = Vec::<Table>::new();
    for one in rows.iter() {
        match analysis_host::table_of_json(one) {
            Err(_reason) => {
                return None;
            }
            Ok(table) => {
                decoded.push(table);
            }
        }
    }
    return Some(decoded);
}

/// The text one payload value carries: a string verbatim, every other JSON
/// value as its compact text.
fn value_text(value: &Value) -> String {
    match value {
        Value::String(text) => {
            return text.to_string();
        }
        other => {
            return other.to_string();
        }
    }
}

// ============================================================================
// Tests — T1-render
// ============================================================================

#[cfg(test)]
mod tests {
    use super::*;

    /// Read the core protocol doc, the source of truth the pinned renderings
    /// come from. The test binary runs from the `cli` package directory or from
    /// the workspace root, whichever of the two it is started from.
    fn read_doc() -> String {
        match std::fs::read_to_string("doc/architecture/core-protocol.md") {
            Ok(text) => {
                return text;
            }
            Err(_reason) => match std::fs::read_to_string("../doc/architecture/core-protocol.md") {
                Ok(text) => {
                    return text;
                }
                Err(_other) => {
                    panic!(
                        "cannot open doc/architecture/core-protocol.md from the cli package directory or from the workspace root"
                    );
                }
            },
        }
    }

    /// The JSON line of the fenced `test-example` block that the marker `id`
    /// introduces. This mirrors the doc reading of `proto::codec` (whose helpers
    /// are package-private to that package), so the doc keeps being the source.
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

    /// Decode one doc example and render it — the doc example in, the text a
    /// user sees out.
    fn render_doc_example(id: &str) -> String {
        let line = doc_example(id);
        match proto::codec::decode_line(&line) {
            Err(reason) => {
                panic!(
                    "the doc example of {id} must decode: {}",
                    proto::codec::error_text(&reason)
                );
            }
            Ok(proto::codec::Message::Inbound(command)) => {
                panic!("the example of {id} is a command, not an event: {command:?}");
            }
            Ok(proto::codec::Message::Outbound(event)) => {
                return render_event(&event);
            }
        }
    }

    #[test]
    fn t1_render_hello_is_the_doc_shape() {
        assert_eq!(
            render_doc_example("core-handshake-response"),
            "hello core-1 protocol 1"
        );
    }

    #[test]
    fn t1_render_progress_is_the_doc_shape() {
        // The pinned line of the plan: `progress 12/30 bank_a.pdf`, with the
        // `cmd` of the event in front of the count.
        assert_eq!(
            render_doc_example("core-event-progress"),
            "progress import 12/30 bank_a.pdf"
        );
    }

    #[test]
    fn t1_render_progress_bytes_is_the_doc_shape() {
        // Issue #21 (D3-A): the byte-counted phase renders INTEGER MiB (the
        // division rounds DOWN), the unit once after the pair — the pinned
        // example is `progress analyze 211/470 MiB model.safetensors`.
        assert_eq!(
            render_doc_example("core-event-progress-bytes"),
            "progress analyze 211/470 MiB model.safetensors"
        );
    }

    #[test]
    fn t1_render_log_is_the_doc_shape() {
        assert_eq!(
            render_doc_example("core-event-log"),
            "log info probe: bank_a importer supported"
        );
    }

    #[test]
    fn t1_render_error_is_the_doc_shape() {
        assert_eq!(
            render_doc_example("core-event-error"),
            "error [unknown-command] unknown command: frob"
        );
    }

    #[test]
    fn t1_render_cancelled_is_the_doc_shape() {
        assert_eq!(
            render_doc_example("core-event-cancelled"),
            "cancelled import"
        );
    }

    #[test]
    fn t1_render_result_import_is_pairs() {
        assert_eq!(
            render_doc_example("core-event-result-import"),
            "import: added=12; annotations=3; linked=2"
        );
    }

    #[test]
    fn t1_render_result_set_category_is_pairs() {
        assert_eq!(
            render_doc_example("core-event-result-affected"),
            "set-category: affected=183"
        );
    }

    #[test]
    fn t1_render_result_report_is_pairs() {
        assert_eq!(
            render_doc_example("core-event-result-report"),
            "report: format=html; path=report/2024.html; year=2024"
        );
    }

    #[test]
    fn t1_render_result_analyze_is_the_markdown_table() {
        // The doc's analyze result, rendered as the markdown table of 5.6 with
        // money formatted by `money::print_with_currency` — the minor units of the wire never
        // reappear as digits.
        let rendered = render_doc_example("core-event-result-analyze");
        let expected = "analyze: name=biggest-spendings; year=2024\n\n  \
                         | date | description | amount |\n  |---|---|---|\n  \
                         | 2024-01-24 | MEGA MART 04 | -1.234,56 € |";
        assert_eq!(rendered, expected);
        assert!(
            rendered.contains("-1.234,56 €"),
            "the amount is formatted, not raw minor units: {rendered}"
        );
        assert!(
            !rendered.contains("-123456"),
            "the wire digits are gone: {rendered}"
        );
    }

    #[test]
    fn t1_render_optional_parts_stay_optional() {
        // A progress event with no file at all, and an error with no `cmd`.
        assert_eq!(
            render_event(&Event::Progress("import".to_string(), 3, 10, None, None)),
            "progress import 3/10"
        );
        assert_eq!(
            render_event(&Event::Error(
                None,
                ErrorReason::Io,
                "disk full".to_string()
            )),
            "error [io] disk full"
        );
        assert_eq!(render_event(&Event::Cancelled(None)), "cancelled");
        assert_eq!(
            render_event(&Event::Log(
                "warn".to_string(),
                "the tree is empty".to_string()
            )),
            "log warn the tree is empty"
        );
        // A code the doc does not name reaches the user verbatim.
        assert_eq!(
            render_event(&Event::Error(
                None,
                ErrorReason::Other("handshake-required".to_string()),
                "no".to_string()
            )),
            "error [handshake-required] no"
        );
    }

    #[test]
    fn t1_render_unknown_payload_shapes_never_panic() {
        // D13/T4 shapes do not exist yet, and a payload the interface does not
        // know is still rendered: pairs for everything, tables only for analyze.
        let payload = match serde_json::from_str::<Map<String, Value>>(
            "{\"pending\":3,\"ids\":[\"a\",\"b\"],\"nested\":{\"x\":1},\"flag\":true,\"nothing\":null}",
        ) {
            Err(reason) => {
                panic!("the test's own payload must parse: {reason}");
            }
            Ok(held) => held,
        };
        assert_eq!(
            render_event(&Event::Result("list-pending".to_string(), payload)),
            "list-pending: flag=true; ids=[\"a\",\"b\"]; nested={\"x\":1}; nothing=null; pending=3"
        );

        // The analyze payload with NO tables is the header line only.
        let none = match serde_json::from_str::<Map<String, Value>>(
            "{\"name\":\"biggest\",\"tables\":[]}",
        ) {
            Err(reason) => {
                panic!("the test's own payload must parse: {reason}");
            }
            Ok(held) => held,
        };
        // Zero tables: the HEADER LINE only — the `tables` key of an analyze
        // result never renders as a pair, empty or not.
        assert_eq!(
            render_event(&Event::Result("analyze".to_string(), none)),
            "analyze: name=biggest"
        );

        // A malformed tables array is handed through as text, not guessed at.
        let broken = match serde_json::from_str::<Map<String, Value>>(
            "{\"name\":\"x\",\"tables\":[{\"nope\":1}]}",
        ) {
            Err(reason) => {
                panic!("the test's own payload must parse: {reason}");
            }
            Ok(held) => held,
        };
        assert_eq!(
            render_event(&Event::Result("analyze".to_string(), broken)),
            "analyze: name=x; tables=[{\"nope\":1}]"
        );
    }

    #[test]
    fn t1_render_tables_of_a_non_analyze_command_never_become_a_table_block() {
        // Cycle-2 review finding 1: the plan pins that the nested `tables` array
        // is handled for `analyze` ONLY. A `tables` key under another command is
        // an unknown payload key, so it is written as a pair and NOTHING else —
        // it must not be rendered twice, once as a pair and once as a block.
        let payload = match serde_json::from_str::<Map<String, Value>>(
            "{\"added\":12,\"tables\":[{\"name\":\"one\",\"columns\":[\"count\"],\"column_types\":[\"count\"],\"rows\":[[1]]}]}",
        ) {
            Err(reason) => {
                panic!("the test's own payload must parse: {reason}");
            }
            Ok(held) => held,
        };
        let rendered = render_event(&Event::Result("import".to_string(), payload));
        assert_eq!(
            rendered,
            "import: added=12; tables=[{\"column_types\":[\"count\"],\"columns\":[\"count\"],\"name\":\"one\",\"rows\":[[1]]}]"
        );
        // The markdown of a table never appears under a command that did not ask
        // for an analysis, and the payload key is not rendered twice.
        assert!(
            !rendered.contains("| count |"),
            "no table block for an import result: {rendered:?}"
        );
        assert!(
            !rendered.contains("|---|"),
            "no table separator for an import result: {rendered:?}"
        );
        assert_eq!(
            rendered.matches("tables=").count(),
            1,
            "the tables key renders exactly once: {rendered:?}"
        );
    }

    #[test]
    fn t1_render_progress_with_an_empty_file_has_no_trailing_space() {
        // Cycle-2 review finding 3: an empty name shows nothing, and so adds no
        // separator either — the line never ends in an invisible space.
        assert_eq!(
            render_event(&Event::Progress(
                "import".to_string(),
                0,
                0,
                Some(String::new()),
                None
            )),
            "progress import 0/0"
        );
        assert_eq!(
            render_event(&Event::Progress(
                "".to_string(),
                1,
                2,
                Some(String::new()),
                None
            )),
            "progress 1/2"
        );
        // A non-empty name still shows, and the absent name stays absent.
        assert_eq!(
            render_event(&Event::Progress(
                "import".to_string(),
                1,
                2,
                Some("a.pdf".to_string()),
                None
            )),
            "progress import 1/2 a.pdf"
        );
    }

    #[test]
    fn t1_render_progress_units_stay_told_not_guessed() {
        // Issue #21 (D3-A): the `bytes` unit renders integer MiB, rounding
        // DOWN, with the unit once after the pair and the same optional
        // `file` rule; NO unit renders exactly the old shape; an unknown
        // unit is shown as the plain counters rather than invented.
        assert_eq!(
            render_event(&Event::Progress(
                "analyze".to_string(),
                221457152,
                492837888,
                Some("model.safetensors".to_string()),
                Some("bytes".to_string()),
            )),
            "progress analyze 211/470 MiB model.safetensors"
        );
        // Below one whole MiB both counters round to 0 — never a hidden
        // "nothing shown is nothing done".
        assert_eq!(
            render_event(&Event::Progress(
                "analyze".to_string(),
                1048575,
                1048576,
                None,
                Some("bytes".to_string()),
            )),
            "progress analyze 0/1 MiB"
        );
        // The item-counted shape is UNTOUCHED by the field's existence…
        assert_eq!(
            render_event(&Event::Progress(
                "analyze".to_string(),
                221457152,
                492837888,
                None,
                None,
            )),
            "progress analyze 221457152/492837888"
        );
        // …and so is a unit this renderer does not know.
        assert_eq!(
            render_event(&Event::Progress(
                "analyze".to_string(),
                3,
                10,
                None,
                Some("furlongs".to_string()),
            )),
            "progress analyze 3/10"
        );
    }

    #[test]
    fn t1_render_two_tables_are_two_blocks() {
        // Several tables from one analysis: one blank-line-separated block each,
        // and the empty result payload is the bare header.
        let held = match serde_json::from_str::<Map<String, Value>>(
            "{\"name\":\"two\",\"tables\":[\
              {\"name\":\"one\",\"columns\":[\"count\"],\"column_types\":[\"count\"],\"rows\":[[1]]},\
              {\"name\":\"two\",\"columns\":[\"text\"],\"column_types\":[\"text\"],\"rows\":[]}]}",
        ) {
            Err(reason) => {
                panic!("the test's own payload must parse: {reason}");
            }
            Ok(held) => held,
        };
        let rendered = render_event(&Event::Result("analyze".to_string(), held));
        // The second table has no rows, so it renders its header only (5.1).
        assert_eq!(
            rendered,
            "analyze: name=two\n\n  | count |\n  |---|\n  | 1 |\n\n  | text |\n  |---|"
        );
    }

    #[test]
    fn t1_render_result_without_payload_is_the_bare_header() {
        let empty = match serde_json::from_str::<Map<String, Value>>("{}") {
            Err(reason) => {
                panic!("the test's own payload must parse: {reason}");
            }
            Ok(held) => held,
        };
        assert_eq!(
            render_event(&Event::Result("shutdown".to_string(), empty)),
            "shutdown:"
        );
    }

    #[test]
    fn t1_render_never_leaves_a_trailing_newline() {
        for id in [
            "core-handshake-response",
            "core-event-progress",
            "core-event-progress-bytes",
            "core-event-log",
            "core-event-error",
            "core-event-cancelled",
            "core-event-result-import",
            "core-event-result-analyze",
        ] {
            let rendered = render_doc_example(id);
            assert!(
                !rendered.ends_with('\n'),
                "no trailing newline in the rendering of {id}: {rendered:?}"
            );
            assert_eq!(
                rendered,
                rendered.trim_end(),
                "the rendering of {id} is trimmed: {rendered:?}"
            );
        }
    }
}
