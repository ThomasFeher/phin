//! The interactive category prompt of the CLI — planning decision D20, issue
//! #16: "CLI could make a similar prompt as the GUI".
//!
//! This is NOT a protocol command: nothing here builds a frame (D1). The
//! prompt is a CLIENT-SIDE loop over the plain commands of T6 — `list-
//! unclassified` and `list-categories` to open the prompt, then per entry the
//! `add-category` / `set-category` pair that corrects one transaction — and it
//! is the reason `main` dispatches the `assign-categories` verb of
//! [`crate::args::Verb::AssignCategories`] here before the generic command
//! send. The ordering rule of T6 is pinned: `add-category` BEFORE
//! `set-category`, and the D12 reason is [`crate::args::SET_CATEGORY_REASON`]
//! ("user"), never a text the user chooses.
//!
//! The loop, entry by entry:
//!
//! * the two listing commands open the prompt — either failing is the run's
//!   error (the caller prints and exits 1 like every other verb's error
//!   path); an empty listing is `nothing unclassified; nothing to do`, a
//!   success with nothing asked;
//! * per entry the entry's own line, then the numbered categories of the tree
//!   IN FILE ORDER (the display order `data-files.md` fixes; a category reads
//!   `parent:name`, a root its bare name), then the answer words `n <name>`
//!   (new category), `s` (skip), `q` (quit);
//! * ONE stdin line per entry — a fresh `read_line` per prompt, never a
//!   shared buffer across entries, so an answer typed after the question
//!   stays exactly there;
//! * an unrecognized answer REPROMPTS the SAME entry; the end of stdin (EOF)
//!   is the pinned quit;
//! * a command error inside the loop prints `error: {text}` and moves on to
//!   the NEXT entry — the loop never aborts (the user's other corrections
//!   are already stored, and a concurrently removed category only loses the
//!   one entry, which stays skipped).

use std::collections::BTreeMap;
use std::io::BufRead;
use std::io::Write;

use serde_json::Map;
use serde_json::Value;

use core::domain::money;
use core::domain::result::Cell;
use core::domain::result::Table;
use proto::command::Command;
use proto::event::Event;

use crate::render;
use crate::session;

/// The D12 reason of every `set-category` this prompt sends — the same fixed
/// [`crate::args::SET_CATEGORY_REASON`], spelled out here because the prompt
/// builds the command itself.
const PROMPT_REASON: &str = "user";

/// What the prompt ended up doing: counters for the summary line, in the shape
/// `main` prints.
#[derive(Debug, Eq, PartialEq)]
pub struct AssignSummary {
    /// Entries the user placed on a category (existing or new).
    pub assigned: usize,
    /// Entries the user skipped — and the entries whose `set-category` then
    /// refused, the concurrently-removed edge, stay counted here.
    pub skipped: usize,
    /// Every unclassified entry the prompt listed, placed or not; `q` leaves
    /// the rest of them uncounted by `assigned`/`skipped`.
    pub total: usize,
}

/// One answer word, read through [`parse_assignment_answer`].
#[derive(Debug, Eq, PartialEq)]
pub enum ParsedAnswer {
    /// A 1-based index into the printed category list.
    Pick(usize),
    /// `n <name>`: invent a new ROOT category.
    New(String),
    /// `s` — and the empty line is a skip too, the bare Enter is an answer.
    Skip,
    /// `q`, or the end of stdin (EOF is the pinned quit).
    Quit,
    /// Anything else: the same entry gets re-prompted.
    Invalid,
}

/// Read the prompt of D20 over `client`, asking the user for a category for
/// every unclassified transaction, and answering nothing but the summary.
///
/// The two listing commands OPEN the prompt; either failing is `Err` with
/// that command's text (the caller prints it and chooses the exit code — the
/// error path of D3). Inside the loop, a command error prints `error: {text}`
/// on `out` and the entry at fault is left skipped; the loop CONTINUES.
pub fn assign_interactive(
    client: &mut session::Client,
    out: &mut impl Write,
) -> Result<AssignSummary, String> {
    // (a) The entries, in the order the daemon's own table promises (date
    // then id) — the listing the prompt walks through top to bottom.
    let listing = run_command(client, out, Command::ListUnclassified(None))?;
    let entries = prompt_entries(&listing)?;
    if entries.len() == 0 {
        let _ = writeln!(out, "nothing unclassified; nothing to do");
        return Ok(AssignSummary {
            assigned: 0,
            skipped: 0,
            total: 0,
        });
    }
    // (b) The tree, as `list-categories` reads it: file order, `parent:name`
    // joined, and NOTHING re-fetched per entry — the user sees one stable
    // numbered list, and the entry it names is the entry on screen.
    // A category the listing does not know any more is exactly the
    // concurrent-removal edge of `set-category` below.
    let categories_payload = run_command(client, out, Command::ListCategories)?;
    let categories = category_rows(&categories_payload)?;

    let mut summary = AssignSummary {
        assigned: 0,
        skipped: 0,
        total: entries.len(),
    };
    'entries: for entry in entries.iter() {
        let _ = writeln!(out, "{}", prompt_line(entry));
        loop {
            for (number, category) in categories.iter().enumerate() {
                let _ = writeln!(out, "  {}  {}", number + 1, category.path);
            }
            let _ = writeln!(out, "  n <name>  new category");
            let _ = writeln!(out, "  s  skip");
            let _ = writeln!(out, "  q  quit");
            let answer = match read_answer_line() {
                // EOF mid-loop is the pinned quit.
                None => ParsedAnswer::Quit,
                Some(line) => parse_assignment_answer(&line, categories.len()),
            };
            match answer {
                ParsedAnswer::Pick(number) => {
                    let path = match categories.get(number - 1) {
                        None => {
                            // The range is checked by the parse; only an
                            // empty tree racing the parse can land here.
                            let _ = writeln!(out, "unrecognized answer, try again");
                            continue;
                        }
                        Some(held) => held.path.to_string(),
                    };
                    match run_command(
                        client,
                        out,
                        Command::SetCategory(entry.id.to_string(), path, PROMPT_REASON.to_string()),
                    ) {
                        Ok(_payload) => {
                            summary.assigned = summary.assigned + 1;
                            continue 'entries;
                        }
                        // The category went away between the listing and the
                        // answer: the error is shown and the ENTRY STAYS
                        // SKIPPED — the loop goes on to the next one.
                        Err(reason) => {
                            let _ = writeln!(out, "error: {reason}");
                            summary.skipped = summary.skipped + 1;
                            continue 'entries;
                        }
                    }
                }
                ParsedAnswer::New(name) => {
                    // The pinned order: ADD before SET. The refusal of the
                    // add (the duplicate, the bad name) prints, and the set
                    // is STILL tried — the existing category of the same
                    // name is what the user meant.
                    match run_command(client, out, Command::AddCategory(name.to_string(), None)) {
                        Ok(_payload) => {}
                        Err(reason) => {
                            let _ = writeln!(out, "error: {reason}");
                        }
                    }
                    match run_command(
                        client,
                        out,
                        Command::SetCategory(
                            entry.id.to_string(),
                            name.to_string(),
                            PROMPT_REASON.to_string(),
                        ),
                    ) {
                        Ok(_payload) => {
                            summary.assigned = summary.assigned + 1;
                        }
                        Err(reason) => {
                            let _ = writeln!(out, "error: {reason}");
                            summary.skipped = summary.skipped + 1;
                        }
                    }
                    continue 'entries;
                }
                ParsedAnswer::Skip => {
                    summary.skipped = summary.skipped + 1;
                    continue 'entries;
                }
                ParsedAnswer::Quit => {
                    break 'entries;
                }
                ParsedAnswer::Invalid => {
                    // The SAME entry, asked again — no command ran, nothing
                    // was stored, nothing was counted.
                    let _ = writeln!(out, "unrecognized answer, try again");
                }
            }
        }
    }
    return Ok(summary);
}

/// The answer word of one prompt line, read with `category_count` as the
/// printed list's length (`0` names no category at all): trimmed, and `q`/`s`
/// and the leading `n` of a new name are case-insensitive. The pure half of
/// the prompt, so the pinned vocabulary answers without a daemon.
pub fn parse_assignment_answer(answer: &str, category_count: usize) -> ParsedAnswer {
    let text = answer.trim();
    if text.len() == 0 {
        return ParsedAnswer::Skip;
    }
    if text.eq_ignore_ascii_case("q") {
        return ParsedAnswer::Quit;
    }
    if text.eq_ignore_ascii_case("s") {
        return ParsedAnswer::Skip;
    }
    if text.chars().all(|one| one.is_ascii_digit()) {
        // A digit word: 1-based, IN RANGE, never `0` — the list is printed
        // with ones, so `0` is no entry and a number out of range is no
        // answer either.
        match text.parse::<usize>() {
            Err(_reason) => {
                return ParsedAnswer::Invalid;
            }
            Ok(number) => {
                if number == 0 || category_count < number {
                    return ParsedAnswer::Invalid;
                }
                return ParsedAnswer::Pick(number);
            }
        }
    }
    if text.len() > 1
        && (text.as_bytes()[0] == b'n' || text.as_bytes()[0] == b'N')
        && (text.as_bytes()[1] == b' ' || text.as_bytes()[1] == b'\t')
    {
        // `n <name>`: the new name follows the answer word (space-mandated
        // so words like `no` cannot invent a category). A bare `n` (or an
        // `n` with only blanks after it) names nothing.
        let name = match text[1..].trim() {
            "" => {
                return ParsedAnswer::Invalid;
            }
            held => held.to_string(),
        };
        return ParsedAnswer::New(name);
    }
    return ParsedAnswer::Invalid;
}

/// One stdin line of the prompt, [`None`] at the end of stdin. A FRESH
/// `read_line` per prompt — never a shared `Lines` iterator across entries:
/// the bytes after the answer the prompt read are the NEXT answer's bytes,
/// exactly as the user typed them, which is what makes the scripted tests
/// (one line per entry) and an interactive terminal behave the same.
fn read_answer_line() -> Option<String> {
    let mut guard = std::io::stdin().lock();
    let mut line = String::new();
    match guard.read_line(&mut line) {
        Err(_reason) => {
            return None;
        }
        Ok(0) => {
            // EOF: zero bytes before a terminal — the pinned quit.
            return None;
        }
        Ok(_count) => {
            return Some(line);
        }
    }
}

/// One unclassified entry, as the prompt line prints it: every column of the
/// daemon's table, decoded by the render's own inverse codec. The amount is
/// the currency-aware text of the row's own currency cell — EUR (or an empty
/// cell) renders the ` €` default, any other code the code itself (decision
/// D3) — formatted by [`core::domain::money::print_with_currency`] and never
/// re-read from digits.
struct PromptEntry {
    id: String,
    date: String,
    amount: String,
    description: String,
    counterparty: String,
}

/// The prompt line of one entry: `{date} {amount} {description}
/// {counterparty} [id {id}]`. The amount is ONE currency-aware token (the
/// separate currency-code column is gone from the line — decision D3): the
/// unit rides on the amount itself, so a USD row reads `2,50 USD`, not
/// `2,50 USD USD`.
fn prompt_line(entry: &PromptEntry) -> String {
    return format!(
        "{} {} {} {} [id {id}]",
        entry.date,
        entry.amount,
        entry.description,
        entry.counterparty,
        id = entry.id
    );
}

/// One category of the tree: the PATH the `set-category` frame needs, joined
/// `parent:name` only when the parent is there (a root category is its bare
/// name, exactly the wire spelling of the `set-category` examples).
struct CategoryRow {
    path: String,
}

/// The daemon's `unclassified` table of a `list-unclassified` payload. A
/// payload without decodable tables, or without the named table, is the
/// `Err` text this run answers with — never a guess.
fn prompt_entries(payload: &Map<String, Value>) -> Result<Vec<PromptEntry>, String> {
    let tables = match render::tables_of(payload) {
        None => {
            return Err("the list-unclassified answer carries no decodable tables".to_string());
        }
        Some(held) => held,
    };
    let table = match named_table(&tables, "unclassified") {
        None => {
            return Err("the list-unclassified answer carries no `unclassified` table".to_string());
        }
        Some(held) => held,
    };
    let mut entries = Vec::<PromptEntry>::new();
    for row in table.rows.iter() {
        let fields = row_by_name(table, row);
        entries.push(PromptEntry {
            id: field_of(&fields, "id"),
            date: field_of(&fields, "date"),
            amount: prompt_amount(table, row),
            description: field_of(&fields, "description"),
            counterparty: field_of(&fields, "counterparty"),
        });
    }
    return Ok(entries);
}

/// The daemon's `categories` table of a `list-categories` payload, as the
/// prompt prints and answers it: file order kept, the rows as they came.
fn category_rows(payload: &Map<String, Value>) -> Result<Vec<CategoryRow>, String> {
    let tables = match render::tables_of(payload) {
        None => {
            return Err("the list-categories answer carries no decodable tables".to_string());
        }
        Some(held) => held,
    };
    let table = match named_table(&tables, "categories") {
        None => {
            return Err("the list-categories answer carries no `categories` table".to_string());
        }
        Some(held) => held,
    };
    let mut rows = Vec::<CategoryRow>::new();
    for row in rows_by_name(table) {
        let parent = field_of(&row, "parent");
        let name = field_of(&row, "name");
        let path = match parent.len() {
            0 => name,
            _ => format!("{parent}:{name}"),
        };
        rows.push(CategoryRow { path: path });
    }
    return Ok(rows);
}

/// The one table of a payload's tables array that goes by `name`.
fn named_table<'a>(tables: &'a [Table], name: &str) -> Option<&'a Table> {
    for table in tables.iter() {
        if table.name == name {
            return Some(table);
        }
    }
    return None;
}

/// The rows of one table, each row the column names mapped to their rendered
/// text — the columns are looked up BY NAME, because the table of T6 is a
/// header of typed columns, not a fixed tuple: a column added by a newer
/// daemon lands nowhere near the prompt's fields.
fn rows_by_name(table: &Table) -> Vec<BTreeMap<String, String>> {
    let mut rows = Vec::<BTreeMap<String, String>>::new();
    for row in table.rows.iter() {
        rows.push(row_by_name(table, row));
    }
    return rows;
}

/// One row of one table, the column names mapped to their rendered text —
/// the same BY NAME decode as [`rows_by_name`], for the caller that walks
/// the typed cells itself (the prompt's currency-aware amount).
fn row_by_name(table: &Table, row: &[Cell]) -> BTreeMap<String, String> {
    let mut one = BTreeMap::<String, String>::new();
    for (column, cell) in table.columns.iter().zip(row.iter()) {
        one.insert(column.name.to_string(), cell_text(cell));
    }
    return one;
}

/// One cell as text: money through [`core::domain::money::print_with_currency`],
/// every other kind its own text.
fn cell_text(cell: &Cell) -> String {
    match cell {
        Cell::Money(amount) => {
            return money::print_with_currency(*amount, "EUR");
        }
        Cell::Count(number) => {
            return number.to_string();
        }
        Cell::Date(text) => {
            return text.to_string();
        }
        Cell::Text(text) => {
            return text.to_string();
        }
    }
}

/// The prompt's amount token of one row (decision D3): the `amount` column's
/// `Cell::Money` minor-unit count printed through
/// [`core::domain::money::print_with_currency`] with the row's `currency`
/// column as its unit — EUR (or an empty cell) renders the ` €` default, any
/// other code the code itself. The count is NEVER re-read from digits: it
/// comes from the wire's typed cell, and both columns are looked up BY NAME.
/// A malformed wire — an amount cell that is not a money cell — falls back to
/// the plain [`cell_text`] rendering, never a panic.
fn prompt_amount(table: &Table, row: &[Cell]) -> String {
    match cell_of(table, row, "amount") {
        Some(Cell::Money(minor)) => {
            let currency = match cell_of(table, row, "currency") {
                Some(Cell::Text(code)) => code.as_str(),
                // A missing or malformed currency cell is the EUR default —
                // the printer itself owns the empty-code ` €` form.
                _ => "",
            };
            return money::print_with_currency(*minor, currency);
        }
        Some(other) => {
            // The amount is not a money cell (a malformed wire): the plain
            // rendering of the cell, never a guess and never a panic.
            return cell_text(other);
        }
        None => {
            // The table does not name the column at all: the empty text,
            // exactly as every absent field renders.
            return String::new();
        }
    }
}

/// The cell one row holds under the named column — BY NAME, the same lookup
/// rule as [`rows_by_name`]: the table is a header of typed columns, not a
/// fixed tuple, so a column added by a newer daemon lands nowhere near the
/// prompt's fields.
fn cell_of<'a>(table: &Table, row: &'a [Cell], name: &str) -> Option<&'a Cell> {
    for (column, cell) in table.columns.iter().zip(row.iter()) {
        if column.name == name {
            return Some(cell);
        }
    }
    return None;
}

/// The named field of one row, the empty text when the row does not name it
/// (the daemon's own columns of T6 do name them all; an absent field renders
/// as nothing rather as a wrong guess).
fn field_of(row: &BTreeMap<String, String>, name: &str) -> String {
    match row.get(name) {
        None => {
            return String::new();
        }
        Some(held) => {
            return held.to_string();
        }
    }
}

/// Run ONE command of the prompt, printing every NON-terminal event rendered
/// (the daemon's warnings stay visible), and answering the payload of the
/// `result`, [`Err`] for an `error` event's text or a lost session.
///
/// The terminal events are NOT printed here: the `result` payload is what the
/// caller decodes, and the `error` text is what the caller prints — the
/// prompt's `error: {text}` line inside the loop, `main`'s error path for the
/// two refresh commands.
fn run_command(
    client: &mut session::Client,
    out: &mut impl Write,
    command: Command,
) -> Result<Map<String, Value>, String> {
    let outcome = client.run(command, &mut |event| match event {
        Event::Result(_cmd, _payload) => {}
        Event::Error(_cmd, _reason, _text) => {}
        Event::Cancelled(_cmd) => {}
        other => {
            let _ = writeln!(out, "{}", render::render_event(other));
        }
    });
    match outcome {
        session::Outcome::Done(Event::Result(_cmd, payload)) => {
            return Ok(payload);
        }
        session::Outcome::Done(other) => {
            // A `cancelled` terminal ends with NOTHING to decode.
            return Err(format!(
                "the command answered {shown}",
                shown = render::render_event(&other)
            ));
        }
        session::Outcome::Error(Event::Error(_cmd, _reason, text)) => {
            return Err(text);
        }
        session::Outcome::Error(other) => {
            return Err(render::render_event(&other));
        }
        session::Outcome::Ended => {
            return Err("the daemon ended the session without answering".to_string());
        }
        session::Outcome::Lost(reason) => {
            return Err(reason);
        }
    }
}

// ============================================================================
// Tests — T8-prompt: the PURE half of the answer words. The prompt's I/O is
// pinned by the integration suite `cli/tests/assign_lifecycle.rs`, which runs
// the REAL client with a scripted stdin against a REAL daemon.
// ============================================================================

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn t8_parse_assignment_answer_skip_and_quit_words_are_both_cases() {
        // `s` / the empty line are the skip, `q` BOTH cases the quit — and so
        // is `S`. Trimmed first, always.
        assert_eq!(parse_assignment_answer("s", 3), ParsedAnswer::Skip);
        assert_eq!(parse_assignment_answer("S", 3), ParsedAnswer::Skip);
        assert_eq!(parse_assignment_answer("", 3), ParsedAnswer::Skip);
        assert_eq!(parse_assignment_answer("   ", 3), ParsedAnswer::Skip);
        assert_eq!(parse_assignment_answer("q", 3), ParsedAnswer::Quit);
        assert_eq!(parse_assignment_answer("Q", 3), ParsedAnswer::Quit);
        assert_eq!(parse_assignment_answer(" q\n", 3), ParsedAnswer::Quit);
    }

    #[test]
    fn t8_parse_assignment_answer_numbers_are_one_based_and_bounded() {
        assert_eq!(parse_assignment_answer("1", 7), ParsedAnswer::Pick(1));
        assert_eq!(parse_assignment_answer("7", 7), ParsedAnswer::Pick(7));
        assert_eq!(parse_assignment_answer(" 2 ", 3), ParsedAnswer::Pick(2));
        // `0` names no line of the printed list, and the line above the
        // count — 42 under 7 — is no answer either. An empty tree answers no
        // number at all.
        assert_eq!(parse_assignment_answer("0", 7), ParsedAnswer::Invalid);
        assert_eq!(parse_assignment_answer("42", 7), ParsedAnswer::Invalid);
        assert_eq!(parse_assignment_answer("8", 7), ParsedAnswer::Invalid);
        assert_eq!(parse_assignment_answer("1", 0), ParsedAnswer::Invalid);
        // A number the wire type cannot hold is no answer either.
        assert_eq!(
            parse_assignment_answer("99999999999999999999999", 7),
            ParsedAnswer::Invalid
        );
    }

    #[test]
    fn t8_parse_assignment_answer_new_category_and_the_garbage() {
        assert_eq!(
            parse_assignment_answer("n groceries", 3),
            ParsedAnswer::New("groceries".to_string())
        );
        // The leading `n` is case-insensitive, the NAME is not touched.
        assert_eq!(
            parse_assignment_answer("N Groceries", 3),
            ParsedAnswer::New("Groceries".to_string())
        );
        // A bare `n` names nothing, and so is refused rather than invented.
        assert_eq!(parse_assignment_answer("n", 3), ParsedAnswer::Invalid);
        assert_eq!(parse_assignment_answer("n   ", 3), ParsedAnswer::Invalid);
        // The space after `n` is mandatory: words like `no` or `nfoo` must
        // NOT invent a category - they are garbage.
        assert_eq!(parse_assignment_answer("no", 3), ParsedAnswer::Invalid);
        assert_eq!(parse_assignment_answer("nfoo", 3), ParsedAnswer::Invalid);
        // Everything else the user typed is garbage, and the entry gets asked
        // again: no word of it becomes a command.
        assert_eq!(parse_assignment_answer("hello", 3), ParsedAnswer::Invalid);
        assert_eq!(parse_assignment_answer("1x", 3), ParsedAnswer::Invalid);
        assert_eq!(parse_assignment_answer("-3", 3), ParsedAnswer::Invalid);
    }

    #[test]
    fn t6_prompt_line_renders_one_currency_aware_amount_token() {
        // The `list-unclassified` wire shape (core-protocol.md): columns
        // id(text), date(date), amount(money), currency(text), description
        // (text), counterparty(text). The prompt line carries ONE amount
        // token with the record's own unit on it — EUR renders ` €`, any
        // other code the code itself (decision D3) — and the separate
        // currency token is gone.
        let payload: Map<String, Value> = serde_json::from_str(
            r#"{"tables":[{"name":"unclassified","columns":["id","date","amount","currency","description","counterparty"],"column_types":["text","date","money","text","text","text"],"rows":[["a1","2024-01-24",-123456,"EUR","MEGA MART","MEGA MART"],["a2","2024-02-02",250,"USD","p","q"]]}]}"#,
        )
        .expect("the fixture payload decodes");
        let entries = prompt_entries(&payload).expect("the unclassified table decodes");
        assert_eq!(entries.len(), 2);
        assert_eq!(
            prompt_line(&entries[0]),
            "2024-01-24 -1.234,56 € MEGA MART MEGA MART [id a1]"
        );
        assert_eq!(prompt_line(&entries[1]), "2024-02-02 2,50 USD p q [id a2]");
    }

    #[test]
    fn t6_prompt_amount_falls_back_without_the_money_cell() {
        // The malformed-wire edges of the amount token, never a panic: an
        // EMPTY currency cell is the EUR default the printer owns.
        let payload: Map<String, Value> = serde_json::from_str(
            r#"{"tables":[{"name":"unclassified","columns":["id","date","amount","currency","description","counterparty"],"column_types":["text","date","money","text","text","text"],"rows":[["a1","2024-01-24",-100,"","d","c"]]}]}"#,
        )
        .expect("the fixture payload decodes");
        let entries = prompt_entries(&payload).expect("the unclassified table decodes");
        assert_eq!(prompt_line(&entries[0]), "2024-01-24 -1,00 € d c [id a1]");
        // The same row with the amount column typed `text` instead of
        // `money`: the wire codec hands the cell over as text, and the
        // prompt renders it as it came instead of guessing.
        let malformed: Map<String, Value> = serde_json::from_str(
            r#"{"tables":[{"name":"unclassified","columns":["id","date","amount","currency","description","counterparty"],"column_types":["text","date","text","text","text","text"],"rows":[["a2","2024-02-02","12,34","USD","d","c"]]}]}"#,
        )
        .expect("the fixture payload decodes");
        let entries = prompt_entries(&malformed).expect("the unclassified table decodes");
        assert_eq!(prompt_line(&entries[0]), "2024-02-02 12,34 d c [id a2]");
    }
}
