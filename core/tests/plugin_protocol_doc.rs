// ============================================================================
// Plan item 7.5 — THE PLUGIN PROTOCOL DOC READ BACK BY A TEST.
//
// Phase 4 deferred the plugin doc test to plan item 7.5
// (`.agents/plans/2026-11-23_phase-4-import-extraction/01_plan.md`), and
// `analysis_host.rs` reads only ONE of the eleven `test-example` markers of
// `doc/architecture/plugin-protocol.md` (`plugin-analyse-request`, through its
// own private copy of `proto`'s doc scan). So the other ten markers and their
// fenced blocks were free to drift from the code. This file is the reader that
// closes that gap: it walks the doc, and asserts what the shipped hosts
// actually accept and produce, so a doc edit that renames, drops or reorders a
// marker or a field fails here.
//
// IT READS REPO FILES AND NOTHING ELSE: no scratch directory, no child process,
// no store — the suite only parses the doc, so the scratch-dir convention of the
// other integration tests does not apply (`find . -name 'test-scratch*'` stays
// empty because there is nothing to clean up). The doc path is resolved by
// walking up from the current directory, the pattern of
// `core/tests/import_lifecycle.rs`'s `fixture_dir()` and of
// `analysis_host.rs`'s `read_plugin_protocol_doc`.
//
// WHY THESE FOUR TESTS AND NOT ONE: they answer different questions — that the
// doc's markers are the known nine (naming), that every block is parseable JSON
// (framing), that the fields named by the doc are the fields the hosts read
// (parity), and that one of those examples survives the core's OWN table codec
// (semantics). A single test could not tell which of those broke.
//
// THE READING MODEL IS COPIED, NOT INVENTED: `marker_id` and the
// marker-then-fence scan mirror `proto/src/codec.rs`'s `doc_examples`, and
// `fenced_block_after` / `keys_of` mirror the private helpers of
// `core/src/technical/analysis_host.rs`. Those items are `#[cfg(test)]` inside
// `proto` (and private inside `core`), so an integration test cannot reuse them
// — the same reason `analysis_host.rs` carries its own copy.
// ============================================================================

use core::domain::result::Cell;
use core::domain::result::Kind;
use core::technical::analysis_host;

/// The doc under test, relative to the workspace root.
const DOC_PATH: &str = "doc/architecture/plugin-protocol.md";

/// The marker line that introduces one example; the marker comment is a plain
/// HTML comment so the doc renders as prose.
const MARKER_PREFIX: &str = "<!-- test-example id=";

/// THE eleven examples of the plugin protocol doc, sorted for a set
/// comparison: the pairs of three verbs, the listing pair of the `analyses`
/// request (issue #14), the transaction object, the annotation object, the
/// analysis table and the error line. Exactly one occurrence of each; an
/// eleventh marker means the doc grew without this list growing with it, and
/// a missing one means a contract the hosts still implement lost its
/// documentation.
const EXAMPLE_IDS: [&str; 11] = [
    "plugin-analyse-request",
    "plugin-analyse-response",
    "plugin-analyses-request",
    "plugin-analyses-response",
    "plugin-error",
    "plugin-extract-annotation",
    "plugin-extract-request",
    "plugin-extract-response",
    "plugin-probe-request",
    "plugin-probe-response",
    "plugin-transaction-object",
];

/// The doc text, found by walking up from the current directory (an integration
/// test runs with cwd = the package directory, so the repo root is the parent).
fn read_plugin_protocol_doc() -> String {
    let start = match std::env::current_dir() {
        Err(reason) => {
            panic!("no current directory to resolve {DOC_PATH} from: {reason}");
        }
        Ok(held) => held,
    };
    let mut dir = start.to_path_buf();
    loop {
        let candidate = dir.join(DOC_PATH);
        if candidate.is_file() {
            match std::fs::read_to_string(&candidate) {
                Err(reason) => {
                    panic!("cannot read {}: {reason}", candidate.display());
                }
                Ok(text) => {
                    return text;
                }
            }
        }
        match dir.parent() {
            None => {}
            Some(parent) => {
                dir = parent.to_path_buf();
                continue;
            }
        }
        panic!(
            "no {DOC_PATH} above the current directory {}; run this suite from a \
             package of the workspace",
            start.display()
        );
    }
}

/// The id of a `<!-- test-example id=<id> -->` line: the text after `id=` up to
/// the first blank, the shape `proto/src/codec.rs`'s `marker_id` reads.
fn marker_id(line: &str) -> String {
    match line.find("id=") {
        None => {
            return String::new();
        }
        Some(index) => {
            let tail = &line[index + 3..];
            match tail.find(' ') {
                None => tail.to_string(),
                Some(end) => tail[..end].to_string(),
            }
        }
    }
}

/// The id of every marker of the doc, in the order they appear. Unlike
/// `doc_examples` of `proto::codec` this keeps the marker list alone, without
/// the fenced lines, because the naming test asserts on the markers.
fn example_ids(text: &str) -> Vec<String> {
    let mut found = Vec::<String>::new();
    for line in text.lines() {
        if line.contains(MARKER_PREFIX) {
            found.push(marker_id(line));
        }
    }
    return found;
}

/// The lines of the fenced block that follows the FIRST doc line containing
/// `marker` — the reading of `analysis_host.rs`'s private `fenced_block_after`
/// and of `proto::codec`'s `#[cfg(test)]` one, neither of which an integration
/// test can reach.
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

/// The key names of a JSON object, sorted for a set comparison (the style of
/// `keys_of` in `analysis_host.rs`).
fn keys_of(held: &serde_json::Value) -> Vec<String> {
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

/// The one JSON object of a doc block that MUST stay one object.
fn one_object(block: &[String], id: &str) -> serde_json::Value {
    match block.len() {
        0 => {
            panic!("the {id} example has an empty fenced block");
        }
        1 => {}
        held => {
            panic!("the {id} example must be ONE line, got {held} in {block:?}");
        }
    }
    match serde_json::from_str(&block[0]) {
        Err(reason) => {
            panic!("the {id} example is not one JSON object [{block:?}]: {reason}");
        }
        Ok(held) => {
            return held;
        }
    }
}

/// The first of a set of keys as a sorted list, for the assertion messages.
fn sorted(values: &[&str]) -> Vec<String> {
    let mut copied = Vec::<String>::new();
    for value in values.iter() {
        copied.push(value.to_string());
    }
    copied.sort();
    return copied;
}

#[test]
fn every_test_example_marker_of_the_plugin_protocol_doc_is_unique_and_known() {
    // NAMING: the doc's markers are exactly the eleven known ids, each of
    // them exactly once. An eleventh, a missing, or a doubled marker all
    // fail here, and every one of them is a doc bug the other three tests
    // cannot point at (they look up blocks BY marker, so a renamed marker
    // reads as an empty block).
    let text = read_plugin_protocol_doc();
    let found = example_ids(&text);
    assert!(
        found.len() == EXAMPLE_IDS.len(),
        "the doc holds {} test-example markers, expected {}; found {found:?}",
        found.len(),
        EXAMPLE_IDS.len()
    );

    let mut sorted_found = found.to_vec();
    sorted_found.sort();
    let mut expected = Vec::<String>::new();
    for id in EXAMPLE_IDS.iter() {
        expected.push(id.to_string());
    }
    assert_eq!(
        sorted_found, expected,
        "the doc's marker ids are not the eleven documented ones"
    );

    for id in EXAMPLE_IDS.iter() {
        let occurrences = found.iter().filter(|held| held == id).count();
        assert!(
            occurrences == 1,
            "the id {id} appears {occurrences} times in the doc, expected once: \
             {found:?}"
        );
    }
}

#[test]
fn every_plugin_protocol_example_block_is_one_json_object() {
    // FRAMING: the encoding is JSON-Lines, so every example is one JSON object
    // per line. The multi-line examples (`extract`, `analyse`, the annotation
    // pair) are conversations, and EACH of their lines is one object; every
    // other example is a single-line example.
    let text = read_plugin_protocol_doc();
    for id in EXAMPLE_IDS.iter() {
        let marker = format!("{MARKER_PREFIX}{id} -->");
        let block = fenced_block_after(&text, &marker);
        assert!(
            block.len() > 0,
            "the {id} example has no fenced block after {marker:?} in the doc"
        );
        for line in block.iter() {
            match serde_json::from_str::<serde_json::Value>(line) {
                Err(reason) => {
                    panic!("the {id} line is not a JSON object [{line}]: {reason}");
                }
                Ok(_held) => {}
            }
        }
    }
}

#[test]
fn the_plugin_protocol_examples_carry_the_fields_the_core_reads() {
    // PARITY, field by field, against what the shipped hosts send and accept.
    // These are the objects the hosts BUILD or READ: a renamed field here is a
    // doc that lies about the wire.
    let text = read_plugin_protocol_doc();

    // The `probe` pair: the core always sends `kind`
    // (`importer_host::plugin_request_line`, called with `KIND_BANK_STATEMENT`),
    // and reads `supported` with `kind` and `name` alongside it.
    let probe_request = one_object(
        &fenced_block_after(&text, &format!("{MARKER_PREFIX}plugin-probe-request -->")),
        "plugin-probe-request",
    );
    assert_eq!(
        keys_of(&probe_request),
        sorted(&["v", "cmd", "file", "kind"]),
        "the probe request carries the file AND the kind, which the core always sends"
    );
    let probe_answer = one_object(
        &fenced_block_after(&text, &format!("{MARKER_PREFIX}plugin-probe-response -->")),
        "plugin-probe-response",
    );
    assert_eq!(
        keys_of(&probe_answer),
        sorted(&["v", "event", "supported", "kind", "name"]),
        "the probe answer carries `supported` plus the `kind`/`name` the core \
         logs (never trusts)"
    );

    // The `extract` request and the transaction lines it answers with: the
    // transaction line of a plugin is read by
    // `importer_host::transaction_of_plugin_line`, which names exactly these
    // fields (`id` is DISCARDED, so it must not appear in the example the doc
    // shows a plugin sending).
    let extract_request = one_object(
        &fenced_block_after(&text, &format!("{MARKER_PREFIX}plugin-extract-request -->")),
        "plugin-extract-request",
    );
    assert_eq!(
        keys_of(&extract_request),
        sorted(&["v", "cmd", "file", "kind"]),
        "the extract request carries the same fields as the probe request"
    );
    let extract_block = fenced_block_after(
        &text,
        &format!("{MARKER_PREFIX}plugin-extract-response -->"),
    );
    assert!(
        extract_block.len() == 3,
        "the extract example is two transaction lines and the terminator, got {extract_block:?}"
    );
    for line in extract_block[..extract_block.len() - 1].iter() {
        let held = match serde_json::from_str::<serde_json::Value>(line) {
            Err(reason) => {
                panic!("the extract example line is not JSON [{line}]: {reason}");
            }
            Ok(held) => held,
        };
        assert_eq!(
            keys_of(&held),
            sorted(&[
                "v",
                "event",
                "date",
                "amount",
                "currency",
                "description",
                "counterparty",
                "source"
            ]),
            "a transactions line carries the provenance `source` and no `id`, \
             which the core discards: {line}"
        );
    }
    let terminator = match serde_json::from_str::<serde_json::Value>(
        extract_block[extract_block.len() - 1].as_str(),
    ) {
        Err(reason) => {
            panic!("the terminator line is not JSON: {reason}");
        }
        Ok(held) => held,
    };
    assert_eq!(
        keys_of(&terminator),
        sorted(&["v", "event"]),
        "the terminator line of the extract example carries nothing but the event"
    );

    // The annotation object, the plan item 7.6 channel: `text` and `source` are
    // required strings, `items` and `confidence` optional, and the core
    // rewrites the confidence and the id of the row it stores.
    let annotation_lines = fenced_block_after(
        &text,
        &format!("{MARKER_PREFIX}plugin-extract-annotation -->"),
    );
    assert!(
        annotation_lines.len() == 2,
        "the annotation example is one annotation line and its terminator, got {annotation_lines:?}"
    );
    let annotation = match serde_json::from_str::<serde_json::Value>(&annotation_lines[0]) {
        Err(reason) => {
            panic!("the annotation example is not JSON: {reason}");
        }
        Ok(held) => held,
    };
    assert_eq!(
        keys_of(&annotation),
        sorted(&["v", "event", "text", "items", "source", "confidence"]),
        "the annotation object carries no id and no ref: the core recomputes \
         both, and forces the confidence to the pending value"
    );

    // The analyse request: the whole dataset, the tree and the year in one
    // line, compared field-by-field to `analysis_host::analyse_request_line`
    // by that module's own test.
    let analyse_request = one_object(
        &fenced_block_after(&text, &format!("{MARKER_PREFIX}plugin-analyse-request -->")),
        "plugin-analyse-request",
    );
    assert_eq!(
        keys_of(&analyse_request),
        sorted(&["v", "cmd", "name", "transactions", "categories", "year"]),
        "the analyse request names the dataset, the tree and the year"
    );

    // The `analyses` pair of issue #14 (the listing verb): the request
    // carries NOTHING but `v` and `cmd` — and the request the host actually
    // builds (`analysis_host::analyses_request_line`) carries the same SET of
    // keys as the doc example. The response is ONE line, the `analyses`
    // event; its `end` terminator is the very line the `analyse` example
    // shows, named in the doc's prose, so the block holds only the event.
    let analyses_request = one_object(
        &fenced_block_after(
            &text,
            &format!("{MARKER_PREFIX}plugin-analyses-request -->"),
        ),
        "plugin-analyses-request",
    );
    assert_eq!(
        keys_of(&analyses_request),
        sorted(&["v", "cmd"]),
        "the listing request carries no parameters at all"
    );
    assert_eq!(
        analyses_request
            .get("cmd")
            .and_then(serde_json::Value::as_str),
        Some("analyses"),
        "the listing verb is `analyses`"
    );
    let built_analyses_request = match serde_json::from_str(&analysis_host::analyses_request_line())
    {
        Err(reason) => {
            panic!("the host's listing request is not one JSON object: {reason}");
        }
        Ok(held) => held,
    };
    assert_eq!(
        keys_of(&built_analyses_request),
        keys_of(&analyses_request),
        "the request the host builds carries exactly the doc example's keys"
    );
    let analyses_answer = one_object(
        &fenced_block_after(
            &text,
            &format!("{MARKER_PREFIX}plugin-analyses-response -->"),
        ),
        "plugin-analyses-response",
    );
    assert_eq!(
        keys_of(&analyses_answer),
        sorted(&["v", "event", "names"]),
        "the listing answer names the plugin's declared analyses"
    );
    assert_eq!(
        analyses_answer
            .get("event")
            .and_then(serde_json::Value::as_str),
        Some("analyses"),
        "the listing event is `analyses`"
    );
    let declared = match analyses_answer
        .get("names")
        .and_then(serde_json::Value::as_array)
    {
        None => {
            panic!("the listing example declares its names in a `names` array");
        }
        Some(rows) => rows.to_vec(),
    };
    assert_eq!(
        declared,
        vec![serde_json::Value::from("expense-count")],
        "the doc example names the very name the contract test pins for the shipped example"
    );

    // The error line: `text` is what the core reports, `plugin` and `code` are
    // logging-only, so the example shows all three.
    let error_line = one_object(
        &fenced_block_after(&text, &format!("{MARKER_PREFIX}plugin-error -->")),
        "plugin-error",
    );
    assert_eq!(
        keys_of(&error_line),
        sorted(&["v", "event", "plugin", "code", "text"]),
        "the error line names the plugin and the code, and the text the core reports"
    );
}

#[test]
fn the_plugin_analyse_response_example_decodes_through_the_table_codec() {
    // SEMANTICS: the table the plugin sends must survive the core's OWN table
    // codec, `analysis_host::table_of_json`, with the column kinds the example
    // declares and the amounts still integer minor units. A doc example the
    // codec refuses is a doc that shows a plugin succeeding at the core's own
    // table reader while that reader would refuse it.
    let text = read_plugin_protocol_doc();
    let block = fenced_block_after(
        &text,
        &format!("{MARKER_PREFIX}plugin-analyse-response -->"),
    );
    assert!(
        block.len() == 2,
        "the analyse response is one table line and the terminator, got {block:?}"
    );
    let table_line = match serde_json::from_str::<serde_json::Value>(&block[0]) {
        Err(reason) => {
            panic!("the analyse response line is not JSON: {reason}");
        }
        Ok(held) => held,
    };
    let table = match analysis_host::table_of_json(&table_line) {
        Err(reason) => {
            panic!("the doc's table example is refused by the core's own table codec: {reason}");
        }
        Ok(table) => table,
    };
    let names: Vec<String> = table
        .columns
        .iter()
        .map(|column| column.name.to_string())
        .collect();
    assert_eq!(
        names,
        vec![
            "date".to_string(),
            "description".to_string(),
            "amount".to_string()
        ],
        "the example's columns are the three the core renders"
    );
    let kinds: Vec<Kind> = table.columns.iter().map(|column| column.kind).collect();
    assert_eq!(
        kinds,
        vec![Kind::Date, Kind::Text, Kind::Money],
        "the declared `column_types` are what the codec reads them to be"
    );
    assert!(
        table.rows.len() == 1,
        "the example table holds one row, got {:?}",
        table.rows
    );
    let cells = match table.rows.first() {
        None => {
            return;
        }
        Some(cells) => cells,
    };
    assert!(
        cells.len() == 3,
        "the row has one cell per column, got {cells:?}"
    );
    assert!(
        cells[2] == Cell::Money(-3999),
        "an amount stays an INTEGER of minor units through the codec, got {:?}",
        cells[2]
    );

    // And the terminator: the same `end` line the hosts read as the end of an
    // answer, and nothing else the codec could trip over.
    let terminator = match serde_json::from_str::<serde_json::Value>(block[1].as_str()) {
        Err(reason) => {
            panic!("the terminator line of the analyse example is not JSON: {reason}");
        }
        Ok(held) => held,
    };
    assert_eq!(
        terminator.get("event").and_then(serde_json::Value::as_str),
        Some("end"),
        "the analyse example ends with the line the hosts stop at"
    );
}
