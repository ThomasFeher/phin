//! The EXAMPLE plugin importer of plan item 7.1: a shipped, runnable
//! `simple-csv` statement reader spoken to over the JSON-Lines framing of
//! `doc/architecture/plugin-protocol.md`. It is an EXAMPLE — it parses the one
//! documented sample format, never a real bank's format.
//!
//! The whole point of the example is that the SAME contract the built-in
//! importers pass (`core/tests/plugin_contract.rs`) proves it, so its
//! implementation of the wire stays exactly as documented there:
//!
//! * one JSON object per request line on stdin, answers on stdout, flushed
//!   after every answer;
//! * every line carries an integer `v`; an absent `v` means `1`, any other
//!   version is answered with an `error` line and the process KEEPS RUNNING;
//! * an unknown `cmd` is answered with an `error` line (`code`
//!   `unknown-command`) and the process KEEPS RUNNING;
//! * the `probe` answer never fails: an unreadable or missing file simply
//!   declines with `supported: false`;
//! * the `extract` answer is one `transactions` line per row, then the `end`
//!   terminator; the plugin never sends an `id` — the core computes the
//!   content-hash id itself;
//! * `source` on every transaction line is the BASENAME of the request's
//!   `file` path, which is what the core's id hash uses, so the id of a row
//!   does not depend on the directory it was read from.
//!
//! # The `simple-csv` statement format (the plugin's documented format)
//!
//! A file is a `simple-csv` statement iff its first non-empty line is exactly
//!
//! ```text
//! # phin-simple-statement v1
//! ```
//!
//! The next non-empty line is a header
//!
//! ```text
//! date;amount;currency;description;counterparty
//! ```
//!
//! (skipped, never parsed). Each later non-empty, non-`#` line must have
//! EXACTLY 5 `;`-separated fields: `date` = `YYYY-MM-DD`, `amount` = signed
//! integer MINOR UNITS (no separators, no decimal point), `currency` = 3
//! upper-case letters, `description` = non-empty, `counterparty` = may be
//! empty.
//!
//! The probe reports the pinned dialect `simple-csv`; the core echoes that
//! kind back on the `extract` request.

use serde_json::Value;
use std::io::BufRead;
use std::io::Write;
use std::path::Path;
use std::path::PathBuf;

/// The magic first non-empty line identifying a `simple-csv` statement.
const MAGIC: &str = "# phin-simple-statement v1";

/// The header line a `simple-csv` statement prints after the magic line;
/// skipped, never parsed.
const HEADER: &str = "date;amount;currency;description;counterparty";

/// The name this example plugin reports in its own answers. The CORE's
/// identity for the plugin is the configured `phin.toml` path, never this.
const PLUGIN: &str = "importer-rust";

/// The dialect this plugin recognizes and the kind the core echoes back on the
/// `extract` request (`plugin-protocol.md`, "`probe` (importer)").
const KIND: &str = "simple-csv";

/// The only protocol version this plugin speaks (`plugin-protocol.md`,
/// "Versioning").
const PROTOCOL: i64 = 1;

/// The number of `;`-separated fields of one data row.
const FIELDS: usize = 5;

/// One validated data row of a `simple-csv` statement, already typed: `amount`
/// is the integer minor-unit count of the wire, never display text.
struct Row {
    /// The canonical `YYYY-MM-DD` date as the file printed it.
    date: String,
    /// The signed integer minor-unit amount.
    amount: i64,
    /// The 3 upper-case currency letters.
    currency: String,
    /// The non-empty description.
    description: String,
    /// The counterparty, empty when the row leaves the field empty.
    counterparty: String,
}

/// How the text of a candidate `simple-csv` statement read.
enum Reading {
    /// The data rows, in file order.
    Rows(Vec<Row>),
    /// Not a `simple-csv` statement at all: unreadable, or a first non-empty
    /// line other than [`MAGIC`].
    NotAStatement,
    /// The 1-based LINE NUMBER of the first data row that breaks the format —
    /// the number the `bad-row` error line names.
    BadRow(usize),
}

/// The `error` answer line of the pinned shape
/// `{"v":1,"event":"error","plugin":...,"code":...,"text":...}`
/// (`plugin-protocol.md`, the error example). `code` and `text` are the
/// caller's; the plugin's own name is put in the `plugin` slot.
fn error_line(code: &str, text: &str) -> Value {
    let mut fields = serde_json::Map::new();
    fields.insert("v".to_string(), Value::from(PROTOCOL));
    fields.insert("event".to_string(), Value::from("error"));
    fields.insert("plugin".to_string(), Value::from(PLUGIN));
    fields.insert("code".to_string(), Value::from(code));
    fields.insert("text".to_string(), Value::from(text));
    return Value::Object(fields);
}

/// The `probe` answer line `{"v":1,"event":"probe","name":...,"supported":
/// ...}`, plus the optional `kind` slot only when one is given — the plugin
/// never sends an empty `kind`.
fn probe_line(supported: bool, kind: Option<&str>) -> Value {
    let mut fields = serde_json::Map::new();
    fields.insert("v".to_string(), Value::from(PROTOCOL));
    fields.insert("event".to_string(), Value::from("probe"));
    fields.insert("name".to_string(), Value::from(PLUGIN));
    fields.insert("supported".to_string(), Value::from(supported));
    match kind {
        None => {}
        Some(dialect) => {
            fields.insert("kind".to_string(), Value::from(dialect));
        }
    }
    return Value::Object(fields);
}

/// The `end` terminator of an `extract` answer, `{"v":1,"event":"end"}`.
fn end_line() -> Value {
    let mut fields = serde_json::Map::new();
    fields.insert("v".to_string(), Value::from(PROTOCOL));
    fields.insert("event".to_string(), Value::from("end"));
    return Value::Object(fields);
}

/// One `transactions` answer line of the wire shape of
/// `plugin-protocol.md` ("Transactions on the wire"): `date`, `amount` as an
/// INTEGER of minor units, `currency`, `description`, `counterparty`,
/// `source`. Deliberately NO `id` field: the core computes the content-hash
/// id, which is what the contract harness asserts.
fn transaction_line(row: &Row, source: &str) -> Value {
    let mut fields = serde_json::Map::new();
    fields.insert("v".to_string(), Value::from(PROTOCOL));
    fields.insert("event".to_string(), Value::from("transactions"));
    fields.insert("date".to_string(), Value::from(row.date.as_str()));
    fields.insert("amount".to_string(), Value::from(row.amount));
    fields.insert("currency".to_string(), Value::from(row.currency.as_str()));
    fields.insert(
        "description".to_string(),
        Value::from(row.description.as_str()),
    );
    fields.insert(
        "counterparty".to_string(),
        Value::from(row.counterparty.as_str()),
    );
    fields.insert("source".to_string(), Value::from(source));
    return Value::Object(fields);
}

/// The text of a request's `file` slot, [`None`] when the request has no
/// path-like `file` string. The path is carried as TEXT: the core writes the
/// lossy text of its own path and the plugin never re-parses it.
fn request_file(request: &Value) -> Option<String> {
    return match request.get("file") {
        None => None,
        Some(value) => match value.as_str() {
            None => None,
            Some(given) => Some(given.to_string()),
        },
    };
}

/// The `source` provenance of a request path: everything after the LAST `/`,
/// which is the basename the core's own id hash uses
/// (`core/src/technical/id.rs`, `source_basename`).
fn basename(path: &str) -> String {
    return match path.rfind('/') {
        None => path.to_string(),
        Some(index) => path[index + 1..].to_string(),
    };
}

/// The whole text of `path` as LOSSY text, [`None`] when the file cannot be
/// read at all. Never panics: the probe contract forbids a failing probe.
fn read_lossy(path: &Path) -> Option<String> {
    return match std::fs::read(path) {
        Err(_reason) => None,
        Ok(bytes) => Some(String::from_utf8_lossy(&bytes).to_string()),
    };
}

/// True when the first non-empty line of `text` is exactly [`MAGIC`], the one
/// condition that makes a file a `simple-csv` statement.
fn first_line_is_statement(text: &str) -> bool {
    for raw in text.split('\n') {
        let line = raw.strip_suffix('\r').unwrap_or(raw);
        if line.len() == 0 {
            continue;
        }
        return line == MAGIC;
    }
    return false;
}

/// True when `text` is a canonical `YYYY-MM-DD` calendar date — exactly the
/// form `core::domain::date::parse` round-trips, so a row this plugin accepts
/// is a row the core can store.
fn date_is_canonical(text: &str) -> bool {
    let parts: Vec<&str> = text.split('-').collect();
    if parts.len() != 3 {
        return false;
    }
    if parts[0].len() != 4 || parts[1].len() != 2 || parts[2].len() != 2 {
        return false;
    }
    for part in &parts {
        if !part.chars().all(|c| c.is_ascii_digit()) {
            return false;
        }
    }
    let year: i64 = match parts[0].parse() {
        Err(_reason) => {
            return false;
        }
        Ok(number) => number,
    };
    let month: i64 = match parts[1].parse() {
        Err(_reason) => {
            return false;
        }
        Ok(number) => number,
    };
    let day: i64 = match parts[2].parse() {
        Err(_reason) => {
            return false;
        }
        Ok(number) => number,
    };
    if month < 1 || month > 12 {
        return false;
    }
    let leap = (year % 4 == 0 && year % 100 != 0) || year % 400 == 0;
    let days: i64 = match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 => {
            if leap {
                29
            } else {
                28
            }
        }
        _ => 0,
    };
    return day >= 1 && day <= days;
}

/// True when `text` names a currency the format allows: 3 ASCII upper-case
/// letters.
fn currency_is_valid(text: &str) -> bool {
    return text.len() == 3 && text.chars().all(|letter| letter.is_ascii_uppercase());
}

/// The typed [`Row`] of one data line, [`None`] when the line breaks the
/// format (wrong field count, non-integral amount, bad date, bad currency, or
/// an empty description — `counterparty` may be empty).
fn row_of(line: &str) -> Option<Row> {
    let fields: Vec<&str> = line.split(';').collect();
    if fields.len() != FIELDS {
        return None;
    }
    if !date_is_canonical(fields[0]) {
        return None;
    }
    let amount: i64 = match fields[1].parse() {
        Err(_reason) => {
            return None;
        }
        Ok(number) => number,
    };
    if !currency_is_valid(fields[2]) {
        return None;
    }
    if fields[3].len() == 0 {
        return None;
    }
    return Some(Row {
        date: fields[0].to_string(),
        amount,
        currency: fields[2].to_string(),
        description: fields[3].to_string(),
        counterparty: fields[4].to_string(),
    });
}

/// Read the data rows of an already-identified `simple-csv` statement:
/// [`Reading::BadRow`] names the 1-based line number of the first line that
/// breaks the format, [`Reading::NotAStatement`] is NOT produced here (the
/// magic check already ran, and [`MAGIC`] is the only requirement of the
/// format's first line).
fn rows_of(text: &str) -> Reading {
    let mut rows: Vec<Row> = Vec::new();
    let mut expected = 1;
    for (number, raw) in text.split('\n').enumerate() {
        let line: &str = raw.strip_suffix('\r').unwrap_or(raw);
        let line_number: usize = number + 1;
        // The magic marker is a `#` line, so it is recognized BEFORE the
        // comment skip. An empty line and any other `#` comment carry no row
        // of their own; the number named by a `bad-row` answer is a LINE
        // number of the file, so it counts every line, empty ones included.
        if line == MAGIC {
            expected = 2;
            continue;
        }
        if line.len() == 0 || line.starts_with('#') {
            continue;
        }
        if expected == 2 && line == HEADER {
            expected = 3;
            continue;
        }
        match row_of(line) {
            None => {
                return Reading::BadRow(line_number);
            }
            Some(row) => {
                rows.push(row);
                expected = 3;
            }
        }
    }
    return Reading::Rows(rows);
}

/// The [`Reading`] of the candidate file at `path`: [`Reading::NotAStatement`]
/// for an unreadable file or one whose first non-empty line is not [`MAGIC`],
/// the rows or the first bad line number otherwise.
fn reading_of(path: &Path) -> Reading {
    let text = match read_lossy(path) {
        None => {
            return Reading::NotAStatement;
        }
        Some(held) => held,
    };
    if !first_line_is_statement(&text) {
        return Reading::NotAStatement;
    }
    return rows_of(&text);
}

/// The answer to a `probe` request: `supported: true` and the pinned kind for
/// a `simple-csv` statement, a plain decline for anything else. The probe
/// NEVER answers an error line — the probe cannot fail.
fn answer_probe(request: &Value) -> Vec<Value> {
    let supported = match request_file(request) {
        None => false,
        Some(given) => {
            let as_path = PathBuf::from(&given);
            match read_lossy(&as_path) {
                None => false,
                Some(text) => first_line_is_statement(&text),
            }
        }
    };
    if supported {
        return vec![probe_line(true, Some(KIND))];
    }
    return vec![probe_line(false, None)];
}

/// The answer to an `extract` request: one `transactions` line per data row
/// (`source` the BASENAME of the request's path) and then the `end`
/// terminator; on a malformed data row exactly ONE `bad-row` error line and
/// the terminator, with NO transactions.
fn answer_extract(request: &Value) -> Vec<Value> {
    let given = match request_file(request) {
        None => String::new(),
        Some(path) => path,
    };
    let source = basename(&given);
    let read = reading_of(Path::new(&given));
    let rows = match read {
        Reading::Rows(rows) => rows,
        Reading::BadRow(number) => {
            return vec![
                error_line(
                    "bad-row",
                    &format!("importer-rust: line {number} is not a valid statement row"),
                ),
                end_line(),
            ];
        }
        Reading::NotAStatement => {
            // The pinned code for a broken statement stays `bad-row`; only
            // the text says the file is not a statement at all, because the
            // probe accepted it and the file changed under us.
            return vec![
                error_line(
                    "bad-row",
                    &format!("importer-rust: {given} is not a phin-simple-statement file"),
                ),
                end_line(),
            ];
        }
    };
    let mut answers: Vec<Value> = Vec::new();
    for row in rows.iter() {
        answers.push(transaction_line(row, &source));
    }
    answers.push(end_line());
    return answers;
}

/// Every answer line of one parsed request object, in the order they go out:
/// one line for the version, `cmd`, and I/O refusals, many for an `extract`.
///
/// An unknown `cmd` is the `unknown-command` error line and the plugin KEEPS
/// RUNNING (`plugin-protocol.md`, "Versioning": an unknown `cmd` must be
/// answered and survived).
fn answer_request(request: &Value) -> Vec<Value> {
    match request.get("v") {
        None => {}
        Some(version) => {
            if version.as_i64() != Some(PROTOCOL) {
                let named = match version.as_i64() {
                    None => version.to_string(),
                    Some(number) => number.to_string(),
                };
                return vec![error_line(
                    "unsupported-version",
                    &format!("unsupported version: {named}"),
                )];
            }
        }
    }
    let cmd = match request.get("cmd") {
        None => String::new(),
        Some(value) => match value.as_str() {
            None => value.to_string(),
            Some(given) => given.to_string(),
        },
    };
    match cmd.as_str() {
        "probe" => {
            return answer_probe(request);
        }
        "extract" => {
            return answer_extract(request);
        }
        _given => {
            return vec![error_line(
                "unknown-command",
                &format!("unknown command: {cmd}"),
            )];
        }
    }
}

/// The plugin's whole life: read one request line at a time from stdin and
/// answer it on stdout, flushing after every answer, until stdin ends.
///
/// An empty or unparsable line is the `invalid-request` error line and the
/// plugin keeps running; a read error means the request pipe is gone, which is
/// the only thing that ends the process besides its stdin closing.
fn main() {
    let stdin = std::io::stdin();
    let mut source = stdin.lock();
    let stdout = std::io::stdout();
    let mut sink = stdout.lock();
    loop {
        let mut line = String::new();
        match source.read_line(&mut line) {
            Err(_reason) => {
                return;
            }
            Ok(0) => {
                return;
            }
            Ok(_count) => {}
        }
        let text = line.trim_end_matches(['\r', '\n']);
        let answers: Vec<Value> = match serde_json::from_str::<Value>(text) {
            Err(_reason) => {
                vec![error_line(
                    "invalid-request",
                    "importer-rust: request is not one JSON object",
                )]
            }
            Ok(held) => {
                if !held.is_object() {
                    vec![error_line(
                        "invalid-request",
                        "importer-rust: request is not one JSON object",
                    )]
                } else {
                    answer_request(&held)
                }
            }
        };
        for answer in answers.iter() {
            match serde_json::to_string(answer) {
                Err(_reason) => {
                    return;
                }
                Ok(encoded) => match writeln!(sink, "{encoded}") {
                    Err(_reason) => {
                        return;
                    }
                    Ok(_count) => {}
                },
            }
        }
        match sink.flush() {
            Err(_reason) => {
                return;
            }
            Ok(()) => {}
        }
    }
}
