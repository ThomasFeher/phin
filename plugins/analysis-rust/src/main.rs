//! The EXAMPLE analysis plugin of plan item 7.3: a shipped, runnable analysis
//! plugin spoken to over the JSON-Lines framing of
//! `doc/architecture/plugin-protocol.md`. It is an EXAMPLE — it computes ONE
//! documented analysis (`expense-count`) from the dataset the core hands it, and
//! declines every other name. Like every plugin of decision D1 it is a black
//! box: it imports NO workspace crate, only `serde_json`, and knows the wire
//! from the protocol document alone.
//!
//! The request shape (`plugin-protocol.md`, "`analyse` (analysis plugin)") is
//! one line per requested analysis, carrying the FULL current dataset:
//!
//! ```text
//! {"v":1,"cmd":"analyse","name":"expense-count",
//!  "transactions":[{"date":"2024-01-03","amount":-3999,"currency":"EUR",
//!                   "description":"REWE MARKT 12","counterparty":"REWE MARKET",
//!                   "source":"bank_a.pdf","category":"food:supermarket"}],
//!  "categories":[{"parent":"","name":"food"},{"parent":"food","name":"supermarket"}],
//!  "year":2024}
//! ```
//!
//! and the answer is the TWO-LINE answer pair of the protocol — one `table`
//! line and then the `end` terminator — or, for a name this plugin does not
//! implement, a bare `end` with no table at all, which the core reads as a
//! silent decline:
//!
//! ```text
//! {"v":1,"event":"table","name":"expense count 2024","columns":["month","count"],
//!  "column_types":["text","count"],"rows":[["2024-01",2]]}
//! {"v":1,"event":"end"}
//! ```
//!
//! The whole point of the example is that the SAME contract the built-in
//! analyses prove (`core/tests/plugin_contract.rs`) holds for it, so its
//! implementation of the wire stays exactly as documented there:
//!
//! * one JSON object per request line on stdin, answers on stdout, flushed
//!   after every answer, and the process LOOPS: the core writes one `analyse`
//!   line per requested name on the SAME child, so an answer that ends the
//!   process would leave the second name hanging until the 60 s timeout;
//! * every line carries an integer `v`; an absent `v` means `1`, any other
//!   version is answered with an `error` line (`code`
//!   `unsupported-version`) and the process KEEPS RUNNING;
//! * an unknown `cmd` is answered with an `error` line (`code`
//!   `unknown-command`) and the process KEEPS RUNNING — the "answered and
//!   survived" rule of "Versioning";
//! * the plugin never answers `probe`: that verb belongs to importers, and the
//!   core refuses an analysis plugin that answers it;
//! * the plugin answers the listing verb `analyses` with the ONE name it
//!   implements (`analyses_answer_line`) plus the `end` terminator — a
//!   declaration that is listing-only: it never changes which names the
//!   plugin is ASKed for;
//! * a request this plugin cannot work out is the `invalid-request` error line
//!   followed by the `end` terminator, and the plugin never panics.
//!
//! # `expense-count` (the one analysis this example implements)
//!
//! Over the request's `transactions`: when `year` is a number keep only the
//! rows whose `date` starts with `"{year}-"`, and when `year` is `null` keep
//! every row (the whole dataset, NOT year 0). Keep only NEGATIVE amounts
//! (`amount < 0`, the stored minor-unit convention of `data-files.md`), group
//! them by the `YYYY-MM` prefix of their `date`, and print one row per month
//! sorted ascending by the month string: `[month, how many expenses]`. The
//! table is named `expense count`, or `expense count <year>` when a year was
//! given; its columns are `month` and `count`, explicitly typed `text` and
//! `count` — never `date`, because a month key is not a calendar date and the
//! built-in `cashflow` analysis types its month column `text` too.

use serde_json::Value;
use std::collections::BTreeMap;
use std::io::BufRead;
use std::io::Write;

/// The name this example plugin reports in its own answers. The CORE's
/// identity for the plugin is the configured `phin.toml` path, never this.
const PLUGIN: &str = "analysis-rust";

/// The one analysis name this plugin implements. Every other name is declined
/// with a bare `end` (decision D7).
const ANALYSIS: &str = "expense-count";

/// The only protocol version this plugin speaks (`plugin-protocol.md`,
/// "Versioning").
const PROTOCOL: i64 = 1;

/// The length of the `YYYY-MM` month key cut out of the canonical
/// `YYYY-MM-DD` date the store keeps — the same cut the built-in `cashflow`
/// analysis makes.
const MONTH_KEY_LEN: usize = 7;

/// One month of the `expense-count` table: the `YYYY-MM` key and how many
/// negative amounts it holds.
struct Month {
    /// The `YYYY-MM` prefix of the stored canonical dates of that month.
    key: String,
    /// The number of expense rows of that month; never zero (a month with no
    /// expense row never enters the map in the first place).
    count: i64,
}

/// How the counting of one request's `transactions` turned out.
enum Counting {
    /// The months that hold at least one expense, ascending by month key.
    Months(Vec<Month>),
    /// The `transactions` value is no array at all, or one row of it carries a
    /// missing/non-integer `amount` or a missing, too-short or non-string
    /// `date`. This is the `invalid-request` answer, not a result with fewer
    /// rows: guessing a date prefix from a malformed row would be a wrong
    /// number on paper.
    Invalid,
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

/// The `end` terminator, `{"v":1,"event":"end"}`. It also stands ALONE as the
/// silent decline of a name this plugin does not implement: the core reads an
/// `end` with no table as "nothing to add", with no warning.
fn end_line() -> Value {
    let mut fields = serde_json::Map::new();
    fields.insert("v".to_string(), Value::from(PROTOCOL));
    fields.insert("event".to_string(), Value::from("end"));
    return Value::Object(fields);
}

/// The `analyses` answer line, the LISTING answer of
/// `plugin-protocol.md`'s "`analyses` (analysis plugin)": the `names` array
/// holds exactly the one name of [`ANALYSIS`] — this plugin's single source
/// of truth about itself. The declaration is listing-only: it tells the core
/// which name this plugin implements, it never routes or grants anything.
fn analyses_answer_line() -> Value {
    let mut fields = serde_json::Map::new();
    fields.insert("v".to_string(), Value::from(PROTOCOL));
    fields.insert("event".to_string(), Value::from("analyses"));
    fields.insert(
        "names".to_string(),
        Value::Array(vec![Value::from(ANALYSIS)]),
    );
    return Value::Object(fields);
}

/// The `table` answer line of the pinned shape (`plugin-protocol.md`'s table
/// example): `name`, `columns`, the EXPLICIT `column_types` (the protocol makes
/// them optional and lets the core guess by column name; this example names
/// them so the `month` column can never be read as a `date`), and `rows` of
/// `[month string, integer count]` pairs.
fn table_line(name: &str, months: &[Month]) -> Value {
    let mut rows = Vec::<Value>::new();
    for month in months.iter() {
        rows.push(Value::Array(vec![
            Value::String(month.key.to_string()),
            Value::from(month.count),
        ]));
    }
    let mut fields = serde_json::Map::new();
    fields.insert("v".to_string(), Value::from(PROTOCOL));
    fields.insert("event".to_string(), Value::from("table"));
    fields.insert("name".to_string(), Value::from(name));
    fields.insert(
        "columns".to_string(),
        Value::Array(vec![Value::from("month"), Value::from("count")]),
    );
    fields.insert(
        "column_types".to_string(),
        Value::Array(vec![Value::from("text"), Value::from("count")]),
    );
    fields.insert("rows".to_string(), Value::Array(rows));
    return Value::Object(fields);
}

/// The request's `year` slot: [`None`] for JSON `null` — the whole dataset,
/// which is what `null` MEANS and not year 0 — [`Some`] for an integer year,
/// and `false`-looking `Err(())` when the key is absent or names neither a
/// number nor `null`.
fn request_year(request: &Value) -> Result<Option<i64>, ()> {
    return match request.get("year") {
        None => Err(()),
        Some(Value::Null) => Ok(None),
        Some(value) => match value.as_i64() {
            None => Err(()),
            Some(number) => Ok(Some(number)),
        },
    };
}

/// The [`Month`]s of the request's `transactions` array, filtered by the
/// `year` filter and grouped by their `YYYY-MM` prefix, ascending.
///
/// The `categories` list, the `currency`, `description`, `counterparty` and
/// `source` fields and the derived `category` (including the `"unknown"`
/// spelling the core uses for an unclassifiable row) are IRRELEVANT here and are
/// never required: an absent `counterparty` or `category` reads as nothing to
/// skip. `amount` and `date` are the two fields the counting needs, and they
/// need it exactly: no amount guessing, no date prefix cut short.
fn month_counts(transactions: &Value, year: Option<i64>) -> Counting {
    let rows = match transactions {
        Value::Array(rows) => rows,
        _other => {
            return Counting::Invalid;
        }
    };
    // The year filter of the request, matching the core's own
    // `analyse_categories::belongs_to_year`: the four-digit year prefix of a
    // canonical date followed by the `-` that ends it.
    let prefix = match year {
        None => String::new(),
        Some(value) => format!("{value}-"),
    };
    // A `BTreeMap` IS the ascending-month ordering of the table, keyed by the
    // month STRING, which is what the pinned sort compares.
    let mut months = BTreeMap::<String, i64>::new();
    for row in rows.iter() {
        let held = match row {
            Value::Object(held) => held,
            _other => {
                return Counting::Invalid;
            }
        };
        let amount = match held.get("amount") {
            None => {
                return Counting::Invalid;
            }
            Some(value) => match value.as_i64() {
                None => {
                    return Counting::Invalid;
                }
                Some(number) => number,
            },
        };
        let date = match held.get("date") {
            None => {
                return Counting::Invalid;
            }
            Some(value) => match value.as_str() {
                None => {
                    return Counting::Invalid;
                }
                Some(given) => given,
            },
        };
        if year.is_some() && !date.starts_with(prefix.as_str()) {
            continue;
        }
        // The expense selection: the store keeps an expense as a NEGATIVE
        // minor-unit amount, so `amount < 0` is an expense and everything else
        // (including the exact zero of the pinned convention) is not counted.
        if amount >= 0 {
            continue;
        }
        let key = match date.get(..MONTH_KEY_LEN) {
            None => {
                return Counting::Invalid;
            }
            Some(held) => held.to_string(),
        };
        *months.entry(key).or_insert(0) += 1;
    }
    let mut counted = Vec::<Month>::new();
    for (key, count) in months {
        counted.push(Month { key, count });
    }
    return Counting::Months(counted);
}

/// The answer to one `analyse` request: the `table` line and the `end`
/// terminator for this plugin's own analysis name, a BARE `end` for any other
/// name (the silent decline that lets every plugin field a name it does not
/// know), and the `invalid-request` error line plus the terminator for a request
/// whose `transactions` or `year` cannot be read.
///
/// The NAME is checked FIRST, before any validation: a request for a name this
/// plugin does not implement is nobody's business to grade, and declining it is
/// always right.
fn answer_analyse(request: &Value) -> Vec<Value> {
    let name = match request.get("name") {
        None => "",
        Some(value) => match value.as_str() {
            None => "",
            Some(given) => given,
        },
    };
    if name != ANALYSIS {
        return vec![end_line()];
    }
    let year = match request_year(request) {
        Err(()) => {
            return vec![
                error_line(
                    "invalid-request",
                    "analysis-rust: the analyse request carries no usable \"year\"",
                ),
                end_line(),
            ];
        }
        Ok(held) => held,
    };
    let transactions = match request.get("transactions") {
        None => {
            return vec![
                error_line(
                    "invalid-request",
                    "analysis-rust: the analyse request carries no \"transactions\" array",
                ),
                end_line(),
            ];
        }
        Some(held) => held,
    };
    let months = match month_counts(transactions, year) {
        Counting::Invalid => {
            return vec![
                error_line(
                    "invalid-request",
                    "analysis-rust: the analyse request carries no usable \"transactions\"",
                ),
                end_line(),
            ];
        }
        Counting::Months(held) => held,
    };
    // The table name carries the year when one was given, exactly as the
    // built-in `cashflow` names its own month table `"cash flow 2024"`.
    let table_name = match year {
        None => "expense count".to_string(),
        Some(value) => format!("expense count {value}"),
    };
    return vec![table_line(&table_name, &months), end_line()];
}

/// Every answer line of one parsed request object, in the order they go out.
///
/// An unknown `cmd` is the `unknown-command` error line and the plugin KEEPS
/// RUNNING (`plugin-protocol.md`, "Versioning": an unknown `cmd` must be
/// answered and survived). The importer verb `probe` is one of those unknown
/// commands here: this plugin never answers `probe`, because the core refuses
/// an analysis plugin that does.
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
        "analyse" => {
            return answer_analyse(request);
        }
        // The listing verb: the names THIS plugin provides, then the
        // terminator — and the loop keeps running, exactly like for an
        // `analyse` answer.
        "analyses" => {
            return vec![analyses_answer_line(), end_line()];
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
/// answer it on stdout, flushing after every answer, until stdin ends. THE LOOP
/// IS THE CONTRACT: the core writes one `analyse` line per requested name on
/// the SAME child, so every answer returns to the top of the loop.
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
                    "analysis-rust: request is not one JSON object",
                )]
            }
            Ok(held) => {
                if !held.is_object() {
                    vec![error_line(
                        "invalid-request",
                        "analysis-rust: request is not one JSON object",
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
