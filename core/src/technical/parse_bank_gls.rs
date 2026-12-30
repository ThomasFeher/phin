//! The built-in importer of task T14: a parser for the statement layout of
//! the GLS Gemeinschaftsbank eG Kontokorrent (`testdata/gls.pdf`).
//!
//! Per `doc/architecture/architecture.md` ("Import & Extraction") phin has
//! three built-in statement readers; this is the third one, reading the GLS
//! Kontokorrent layout: `DD.MM.` dates WITHOUT a year, German amount spelling
//! (`1.234,56`) followed by a trailing `S` (debit/Soll) or `H`
//! (credit/Haben) direction letter, and the recipient/usage text wrapped over
//! several continuation lines under every row. It is built on
//! [`crate::technical::pdf_text`] (plan item 4.1) and nothing else: date and
//! amount normalization are delegated to [`crate::domain::date`] and
//! [`crate::domain::money`], the record is built with
//! [`crate::domain::transaction::from_parts`] (the importer constructor, never
//! a minor-unit count), and the provisional id comes from
//! [`crate::technical::id::transaction_base_id`]. Per
//! `doc/architecture/architecture.md` ("one importer per bank") this is a
//! SEPARATE parser from [`crate::technical::parse_bank_a`] and
//! [`crate::technical::parse_bank_b`], not a parameterized shared one; only
//! the report and warning TYPES are shared, imported from
//! [`crate::technical::parse_bank_a`] like the bank B parser does.
//!
//! Two things are deliberately NOT done here (Phase-4 rules, same as the two
//! sibling parsers):
//!
//! * **No occurrence suffix.** The id returned is the bare base id; the `#N`
//!   suffix of duplicated content is assigned by the store when a line is
//!   appended, because it depends on the ids already on file
//!   (`doc/architecture/data-files.md`, `core/src/technical/id.rs::occurrence_id`).
//! * **No counterparty recognition.** `doc/architecture/data-files.md`,
//!   section "`transactions.csv`", documents the counterparty column as the
//!   counterparty name "as recognized by the importer", and the `counterparty`
//!   field of `crate::domain::transaction::Transaction` documents the slot as
//!   "empty when unknown". The Phase-4 importers recognize nothing, so
//!   `counterparty` is the empty string; the description (which for this
//!   layout carries the recipient and usage text a heuristic could read) is
//!   never copied into it (user decision I2, which supersedes planning
//!   decision 18). A later, specified heuristic would fill the slot in this
//!   file and nowhere else.
//!
//! The parser is permissive in one direction only: a statement whose rows do
//! not fit the layout produces a typed [`BankRowWarning`] naming the line and
//! keeps the rest of the file, and a text that is not a GLS statement at all
//! is reported as such but still parsed. It never panics and never writes
//! anything.
//!
//! # The year-inference rule (pinned by tests)
//!
//! The GLS layout prints `DD.MM.` dates with NO year on every row, so the
//! year must be inferred from the statement period. The period is anchored in
//! the header text: the FIRST occurrence of `erstellt am DD.MM.YYYY` (the
//! statement's creation date, which is the LAST possible transaction date of
//! the statement) and, as a fallback, the FIRST occurrence of
//! `alter Kontostand vom DD.MM.YYYY` (the opening balance date, i.e. the first
//! day AFTER the period start). The rule:
//!
//! * With the `erstellt am` anchor: the row's year is the anchor's year, and
//!   it is rolled BACK by one when the row's `MM.`/`DD.` is STRICTLY after the
//!   anchor's `MM.DD` — a date that cannot belong to the finished period can
//!   only be last year's. That is the December-in-January case: a January
//!   statement (`erstellt am 31.01.2025`) carrying `15.12.` rows lands them in
//!   the PREVIOUS year. The year is never rolled forward here.
//! * Without the `erstellt am` anchor (fallback, the period start is the only
//!   bound the text offers): the row's year is the `alter Kontostand`
//!   anchor's year, and it is rolled FORWARD by one when the row's `MM.DD` is
//!   strictly BEFORE the anchor's `MM.DD` (the period crosses the year end, so
//!   a `02.01.` row of a period opened `30.12.` belongs to the NEXT year).
//!   Rows MORE than a handbreadth strictly before that opening day are the
//!   acknowledged gap of this fallback (no end anchor is on file to roll them
//!   back against; real statements carry their `erstellt am` line).
//! * With neither anchor the year cannot be told: every candidate row becomes
//!   a warning naming its line, and no row is silently dated.
//!
//! A statement crossing a year end therefore needs at least one of the two
//! anchors; both observed producers print the first one.
//!
//! # What else the layout contributes
//!
//! * `Bu-Tag` (the first `DD.MM.` token) is the transaction date stored; the
//!   second `DD.MM.` token (`Wert`, the booking value) is READ AND DROPPED:
//!   phin stores one date per transaction, and the posting date is the one
//!   the statement reader sees first.
//! * The description is the row's `Buchungstext` (plus a printed `PN:` token
//!   when present) followed by the folded continuation lines, joined exactly
//!   the way the A/B readers join their column padding: single spaces, with NO
//!   re-hyphenation of a word a wrapped fragment split (`Eink` + `auf bei`
//!   join to `Eink auf bei`, an artifact of this layout's line width the
//!   reader does not guess at).
//! * The page-boundary and balance lines (`alter Kontostand ...`,
//!   `neuer Kontostand ...`, `Übertrag auf/von Blatt N`, the repeated page
//!   header block, the printer marks `4967`/`000`/`K00082341`/`5M`, the
//!   `Bitte beachten Sie die Hinweise ...` line) are never rows: every one of
//!   them is a structural line that also ENDS the continuation block of the
//!   row it follows, so no page debris folds into a description.
//!
//! # Letter-spaced text layers (task T16)
//!
//! Some real GLS statements print (nearly) every word with letter-spacing,
//! so the extracted text carries tokens like `G LS G e m e in s c h a f ts
//! b a n k e G` or `B u - Ta g`. The reader recognizes its OWN anchor
//! structures under that spacing by matching every MARKER, ANCHOR and
//! STRUCTURAL-LINE check against a copy of the line with ALL whitespace
//! removed (compared against the anchor with all whitespace removed too).
//! This normalization NEVER loosens the row grammar: the row-start pair, the
//! amount token and the `S`/`H` letter keep being read from the ORIGINAL
//! line's tokens, where spacing carries meaning (a spaced amount or letter
//! would be a different token shape and stays a warning). Normalization only
//! ever makes the marker/anchor/structural RECOGNITION more tolerant, and
//! the marker strings are long enough that no bank A or bank B statement
//! line normalizes to the GLS marker (pinned by tests).

use std::path::Path;

use crate::domain::date::parse as date_parse;
use crate::domain::money::parse as money_parse;
use crate::domain::money::print as money_print;
use crate::domain::transaction::Transaction;
use crate::domain::transaction::from_parts as transaction_from_parts;
use crate::technical::id::transaction_base_id;
use crate::technical::parse_bank_a::BankRowWarning;
use crate::technical::parse_bank_a::ParseReport;
use crate::technical::pdf_text::PdfTextError;
use crate::technical::pdf_text::extract_text;

/// The currency this layout prints and the only currency the fixture carries;
/// like layouts A and B, the GLS layout has no per-row currency field (the
/// statement header names it, `EUR-Konto`, and no row repeats it).
const CURRENCY: &str = "EUR";

/// Marker naming this statement producer; a text without it on its first line
/// is reported as "not a GLS statement" (the same policy as the two sibling
/// parsers). It is also the content marker the importer host probes with
/// (task T14): no other built-in marker occurs in a GLS statement, and this
/// one occurs in neither bank A nor bank B statement. Recognition is
/// letter-spacing tolerant ([`statement_marker_matches`], task T16).
pub const STATEMENT_MARKER: &str = "GLS Gemeinschaftsbank eG";

/// True when `line` carries the GLS statement marker — verbatim, or with
/// LETTER-SPACED glyphs (task T16: the extracted text of some real GLS
/// statements prints every word spaced out, e.g. `G LS G e m e in s c h a f
/// ts b a n k e G`, so the comparison also runs against the marker and the
/// line EACH with ALL whitespace removed). Exposed to
/// [`crate::technical::importer_host`] as the GLS built-in's probe matcher.
///
/// This is the ONLY letter-spacing tolerance the layout gets: marker words
/// are long enough that no foreign statement's first line (bank A, bank B)
/// normalizes to it, which the importer-host exclusion tests pin.
pub fn statement_marker_matches(line: &str) -> bool {
    if line.contains(STATEMENT_MARKER) {
        return true;
    }
    let wanted = strip_all_whitespace(STATEMENT_MARKER);
    return strip_all_whitespace(line).contains(&wanted);
}

/// `text` with EVERY whitespace character removed (spaces, tabs, form feeds)
/// — the normalization the marker/anchor/structural matching runs against
/// under letter-spaced text layers (task T16). It NEVER touches the row
/// grammar: tokens, amount and direction letter are always read from the
/// ORIGINAL line.
fn strip_all_whitespace(text: &str) -> String {
    let mut compact = String::new();
    for ch in text.chars() {
        if !ch.is_whitespace() {
            compact.push(ch);
        }
    }
    return compact;
}

/// The FIRST original-line position that sits right AFTER `wanted_compact`
/// in `line` normalized through [`strip_all_whitespace`]: the compact copy
/// is searched, and the byte offset into the compact match's end is mapped
/// back to the original line by consuming as MANY NON-whitespace CHARACTERS
/// as the compact prefix up to that byte offset counts (T16 review MEDIUM:
/// bytes and chars were conflated there — one non-ASCII character before
/// the match shifted the tail RIGHT by its excess bytes, silently cutting
/// the anchor date; pinned by `a_spaced_umlaut_before_the_anchor_keeps_the_
/// whole_date`). [`None`] when the compact copy does not carry the needle.
fn rest_after_compact_match<'a>(line: &'a str, wanted_compact: &str) -> Option<&'a str> {
    let compact = strip_all_whitespace(line);
    let at = match compact.find(wanted_compact) {
        None => {
            return None;
        }
        Some(at) => at,
    };
    let want_chars = compact[..at + wanted_compact.len()].chars().count();
    let mut consumed: usize = 0;
    for (index, ch) in line.char_indices() {
        if ch.is_whitespace() {
            continue;
        }
        consumed += 1;
        if consumed == want_chars {
            return Some(&line[index + ch.len_utf8()..]);
        }
    }
    return None;
}

/// Opening-balance line: `alter Kontostand vom DD.MM.YYYY` — the period-START
/// anchor of the year inference (the day AFTER the period start is what the
/// previous period's new balance names).
const OPENING_ANCHOR: &str = "alter Kontostand vom ";

/// Creation line: `erstellt am DD.MM.YYYY` — the period-END anchor of the year
/// inference (the newest possible transaction date of the statement).
const CREATED_ANCHOR: &str = "erstellt am ";

/// Line prefixes that name page structure, not row content: the repeated page
/// header, the balance/running-total lines, and the `Bitte beachten` note.
/// A line starting with any of them is skipped AND ends the continuation block
/// of the preceding row (so page debris never folds into a description). The
/// list deliberately omits `IBAN:`/`BIC:`/`Kontonummer`/`Kontoauszug`: those
/// words occur INSIDE wrapped continuation lines (a usage line naming the
/// customer's IBAN is the common case), and observed statements only ever
/// carry them on header lines, which no open continuation block reaches.
const STRUCTURAL_PREFIXES: [&str; 12] = [
    "GLS Gemeinschaftsbank eG",
    "44774 Bochum",
    "www.gls.de",
    "Kontokorrent",
    "EUR-Konto",
    "Bu-Tag",
    "Vorgang",
    "Sollzins",
    "alter Kontostand",
    "neuer Kontostand",
    "Übertrag auf Blatt",
    "Übertrag von Blatt",
];

/// A whole structural line that is bare printer debris (the page footer of the
/// fixture and the real statements alike carries exactly these lines); like a
/// prefix above, one ends the continuation block of the row before it.
const STRUCTURAL_EXACT: [&str; 4] = ["4967", "000", "K00082341", "5M"];

/// The note every page ends with, matched as a CONTAINS check because the
/// fixture (like the real statements) glues it behind the `5M` printer mark.
const STRUCTURAL_CONTAINS: [&str; 1] = ["Bitte beachten"];

/// One GLS row while it is being read: the row-start line's parts plus the
/// continuation lines folded into it.
struct PendingRow {
    /// 1-based number of the row-start line, what a warning names.
    line: usize,
    /// The `Bu-Tag` token (`DD.MM.`), the date stored.
    bu_tag: String,
    /// The `Wert` token (`DD.MM.`), read and dropped.
    wert: String,
    /// The row-start line's LAST token (`S`/`H`, empty when the line had too
    /// few tokens): the direction letter deciding the sign.
    letter: String,
    /// The row-start line's second-to-last token (empty when the line had too
    /// few tokens): the amount text, German money or the rejected candidate.
    amount_token: String,
    /// The row-start line's tokens between the two dates and the amount, then
    /// the continuation lines' tokens in line order (the description parts).
    parts: Vec<String>,
}

/// Read the PDF at `path` with [`crate::technical::pdf_text::extract_text`] and
/// parse it as a GLS Kontokorrent statement.
///
/// `source` is the provenance string stored in the record (production passes the
/// file name, e.g. `gls.pdf`); [`crate::technical::id::source_basename`]
/// normalizes a path later, so passing a full path still hashes to the same id.
/// A missing `pdftotext` or an unreadable file is the typed [`PdfTextError`] of
/// plan item 4.1, which plan item 4.4/4.8 maps to the `converter-missing` or
/// `io` error code.
pub fn parse_bank_gls(path: &Path, source: &str) -> Result<ParseReport, PdfTextError> {
    let text = match extract_text(path) {
        Err(reason) => {
            return Err(reason);
        }
        Ok(text) => text,
    };
    return Ok(parse_bank_gls_text(&text, source));
}

/// Parse the extracted text of a GLS Kontokorrent statement. Pure: the same
/// text and the same `source` yield a byte-identical [`ParseReport`].
///
/// A line is a candidate row when it starts with TWO `DD.MM.` tokens (the
/// `Bu-Tag`/`Wert` pair); every other line is either a continuation of the
/// open row, a structural line skipped silently, or a page header/footer line
/// skipped silently. A candidate row whose year cannot be inferred, whose
/// amount/direction tail or record cannot be built becomes a
/// [`BankRowWarning`] naming its row-start line, and the parse continues.
pub fn parse_bank_gls_text(text: &str, source: &str) -> ParseReport {
    let mut report = ParseReport {
        transactions: Vec::new(),
        warnings: Vec::new(),
    };

    // The statement-wide check comes first so its warning is the first one a
    // reader sees, and so the rows are still parsed (the broken-variant
    // requirement of the sibling parsers: a damaged header must not lose the
    // rows).
    let recognized = match text.lines().next() {
        None => false,
        Some(head) => statement_marker_matches(head),
    };
    if !recognized {
        report.warnings.push(BankRowWarning {
            line: 0,
            text: "not a GLS statement".to_string(),
        });
    }

    // The year-inference anchors, read ONCE from the WHOLE text (every real
    // statement prints them on its first page; the first occurrence wins so a
    // repeated page header cannot change the period half-way).
    let created = find_anchor(text, CREATED_ANCHOR);
    let opening = find_anchor(text, OPENING_ANCHOR);

    let mut rows: Vec<PendingRow> = Vec::new();
    let mut open: Option<PendingRow> = None;
    for (index, raw_line) in text.lines().enumerate() {
        let line = raw_line.trim();
        let number = index + 1;
        if is_structural(line) {
            // A structural line closes the open row; a bare header/footer or
            // blank line is skipped silently.
            if let Some(closed) = open.take() {
                rows.push(closed);
            }
            continue;
        }
        let tokens: Vec<&str> = line.split_whitespace().collect();
        if starts_with_row_pair(&tokens) {
            if let Some(closed) = open.take() {
                rows.push(closed);
            }
            // The amount token and the direction letter are the row-start
            // line's LAST TWO tokens (the continuation lines never move them:
            // this layout right-aligns the amount on the row's own line); the
            // tokens in front of them start the description.
            let tail: Vec<String> = tokens[2..].iter().map(|t| t.to_string()).collect();
            let (letter, amount_token, parts) = if tail.len() >= 2 {
                (
                    tail[tail.len() - 1].clone(),
                    tail[tail.len() - 2].clone(),
                    tail[..tail.len() - 2].to_vec(),
                )
            } else {
                (String::new(), String::new(), tail)
            };
            open = Some(PendingRow {
                line: number,
                bu_tag: tokens[0].to_string(),
                wert: tokens[1].to_string(),
                letter,
                amount_token,
                parts,
            });
            continue;
        }
        match &mut open {
            None => {
                // Text outside any row: page-header and account-holder lines
                // before the first row, printer debris after the last one.
                continue;
            }
            Some(pending) => {
                for token in tokens {
                    pending.parts.push(token.to_string());
                }
            }
        }
    }
    if let Some(closed) = open.take() {
        rows.push(closed);
    }

    for row in rows {
        match build_row(&row, &created, &opening, source) {
            Err(reason) => {
                report.warnings.push(BankRowWarning {
                    line: row.line,
                    text: reason,
                });
            }
            Ok(record) => {
                report.transactions.push(record);
            }
        }
    }
    return report;
}

/// True when `line` (already trimmed) is page structure and never row content:
/// a blank or form-feed-only line, one of the structural prefixes, one of the
/// bare printer marks, or the `Bitte beachten` note. Each check also runs
/// against the WHITESPACE-STRIPPED copy of the line (task T16: letter-spaced
/// text layers print the header/footer words with spaces between glyphs, e.g.
/// `B u - Ta g` or `B itte bea c hten`); the stripped forms of the structural
/// names are what those copies match.
fn is_structural(line: &str) -> bool {
    if line.is_empty() {
        return true;
    }
    let compact = strip_all_whitespace(line);
    for prefix in STRUCTURAL_PREFIXES.iter() {
        if line.starts_with(prefix) || compact.starts_with(&strip_all_whitespace(prefix)) {
            return true;
        }
    }
    for exact in STRUCTURAL_EXACT.iter() {
        if line == *exact || compact == strip_all_whitespace(exact) {
            return true;
        }
    }
    for needle in STRUCTURAL_CONTAINS.iter() {
        if line.contains(needle) || compact.contains(&strip_all_whitespace(needle)) {
            return true;
        }
    }
    return false;
}

/// Locate the year-inference anchor `anchor` in the text: the FIRST line that
/// carries it (verbatim, or letter-spaced through [`strip_all_whitespace`],
/// task T16), and within that line the first token that reads as a
/// `DD.MM.YYYY` date after the anchor's first occurrence. `None` when no line
/// carries the anchor or its date token cannot be read; the date stays
/// normalized here so the comparison runs on the canonical form. The DATE
/// itself is read from the ORIGINAL line's tokens — the row-grammar stance
/// holds: a date split apart by spaces is not an anchor date.
fn find_anchor(text: &str, anchor: &str) -> Option<String> {
    let compact_anchor = strip_all_whitespace(anchor);
    for raw_line in text.lines() {
        let line = raw_line.trim();
        let tail = match line.find(anchor) {
            Some(at) => &line[at + anchor.len()..],
            None => match rest_after_compact_match(line, &compact_anchor) {
                None => {
                    continue;
                }
                Some(rest) => rest,
            },
        };
        for token in tail.split_whitespace() {
            match date_parse(token) {
                Ok(normalized) => {
                    return Some(normalized);
                }
                Err(_) => {}
            }
        }
    }
    return None;
}

/// True when `tokens` open with TWO `DD.MM.` tokens — the `Bu-Tag`/`Wert` pair
/// that marks a GLS row-start line and nothing else in this layout. Page
/// headers, balance lines and continuation lines cannot satisfy it (their
/// first token is never `DD.MM.`), which is why they are handled elsewhere.
fn starts_with_row_pair(tokens: &[&str]) -> bool {
    if tokens.len() < 2 {
        return false;
    }
    return looks_like_gls_date(tokens[0]) && looks_like_gls_date(tokens[1]);
}

/// True when `token` is exactly `DD.MM.` (six bytes: two digits, dot, two
/// digits, dot) with digits in the four digit positions — the GLS row date
/// form, year NOT printed; calendar validity is checked with the inferred year
/// by [`crate::domain::date`], not here.
fn looks_like_gls_date(token: &str) -> bool {
    let bytes = token.as_bytes();
    if bytes.len() != 6 {
        return false;
    }
    for (index, byte) in bytes.iter().enumerate() {
        match index {
            2 | 5 => {
                if *byte != b'.' {
                    return false;
                }
            }
            _ => {
                if *byte < b'0' || *byte > b'9' {
                    return false;
                }
            }
        }
    }
    return true;
}

/// The `(month, day)` of a canonical `YYYY-MM-DD` date, for the year
/// comparison of the inference; the caller built the string, so the fields
/// are there.
fn month_day(normalized: &str) -> (u32, u32) {
    let month: u32 = normalized[5..7].parse::<u32>().unwrap_or(0);
    let day: u32 = normalized[8..10].parse::<u32>().unwrap_or(0);
    return (month, day);
}

/// The four-digit year of a canonical `YYYY-MM-DD` date, as text.
fn year_text(normalized: &str) -> String {
    return normalized[..4].to_string();
}

/// Add one to a four-digit year string; the year ranges this layout needs are
/// plain, and a wrap past `9999` is not reachable from a parsed date.
fn year_plus_one(year: &str) -> String {
    let value: u32 = year.parse::<u32>().unwrap_or(0);
    return format!("{:04}", value + 1);
}

/// Subtract one from a four-digit year string; year `0000` never occurs in a
/// parsed date, and the caller only rolls back after its own check.
fn year_minus_one(year: &str) -> String {
    let value: u32 = year.parse::<u32>().unwrap_or(0);
    return format!("{:04}", value - 1);
}

/// The inferred year for the `DD.MM.` row date, per the module's documented
/// year-inference rule, or the reason no year can be told.
fn infer_year(
    bu_tag: &str,
    created: &Option<String>,
    opening: &Option<String>,
) -> Result<String, String> {
    // The GLS form is DAY-FIRST: `DD.MM.`, so the day is the first pair and
    // the month the second (swapping them would break the whole rule).
    let row_day: u32 = bu_tag[0..2].parse::<u32>().unwrap_or(0);
    let row_month: u32 = bu_tag[3..5].parse::<u32>().unwrap_or(0);
    // The primary anchor: the creation date is the period's LAST date, so any
    // row AFTER it belongs to the PREVIOUS year (the December-in-January
    // case). The year is never rolled forward here.
    match created {
        Some(end) => {
            let (end_month, end_day) = month_day(end);
            let after = row_month > end_month || (row_month == end_month && row_day > end_day);
            if after {
                return Ok(year_minus_one(&year_text(end)));
            }
            return Ok(year_text(end));
        }
        None => {}
    }
    // The fallback anchor: the opening date is the period's FIRST date, so any
    // row BEFORE it belongs to the NEXT year (the period crosses the year
    // end). Documented, and only reached when no `erstellt am` line exists.
    match opening {
        Some(start) => {
            let (start_month, start_day) = month_day(start);
            let before =
                row_month < start_month || (row_month == start_month && row_day < start_day);
            if before {
                return Ok(year_plus_one(&year_text(start)));
            }
            return Ok(year_text(start));
        }
        None => {}
    }
    return Err("no statement period anchor (neuer/alter Kontostand or \
                erstellt am line) to infer the year from"
        .to_string());
}

/// Turn one candidate row (both date tokens already shape-checked) into a
/// transaction, or a human readable reason it is not one.
///
/// The row-start line's parts (after the two dates) end with the amount token
/// and the `S`/`H` direction letter; `S` (debit/Soll) makes the amount
/// negative, `H` (credit/Haben) positive, and a sign printed on the amount
/// token itself is redundant and loses to the letter. The tokens before the
/// amount, plus every folded continuation line, are the description, joined
/// the way the A/B readers join padded columns: single spaces.
fn build_row(
    row: &PendingRow,
    created: &Option<String>,
    opening: &Option<String>,
    source: &str,
) -> Result<Transaction, String> {
    let letter = row.letter.as_str();
    if letter != "S" && letter != "H" {
        return Err(format!(
            "row without a S/H direction letter: {}",
            describe_row(row)
        ));
    }
    let amount_value = match money_parse(&row.amount_token) {
        Err(reason) => {
            return Err(format!(
                "rejected amount {} on row: {} ({reason:?})",
                row.amount_token,
                describe_row(row)
            ));
        }
        Ok(minor_units) => minor_units,
    };
    // The direction letter decides the sign (the layout prints its amounts
    // unsigned); a redundant printed sign on the token is overridden.
    let magnitude = if amount_value < 0 {
        -amount_value
    } else {
        amount_value
    };
    let amount = if letter == "S" { -magnitude } else { magnitude };

    let year = match infer_year(&row.bu_tag, created, opening) {
        Err(reason) => {
            return Err(format!("{} (row: {})", reason, describe_row(row)));
        }
        Ok(year) => year,
    };
    let full_date = format!("{}{}", row.bu_tag, year);
    // `looks_like_gls_date` accepted the shape, so this can only fail on an
    // impossible calendar date such as `29.02` of a non-leap year.
    let date = match date_parse(&full_date) {
        Err(reason) => {
            return Err(format!(
                "rejected date {full_date} on row: {} ({reason:?})",
                describe_row(row)
            ));
        }
        Ok(normalized) => normalized,
    };

    // Everything in `parts` (the row-start line's tokens between the dates
    // and the amount, plus the folded continuation lines) is the transaction
    // text; the runs of spaces `pdftotext -layout` prints between the columns
    // are collapsed into single spaces exactly once.
    let description = row.parts.join(" ");

    // Canonical amount TEXT, never a minor-unit count: `from_parts` takes the
    // display form, so re-rendering through `money::print` is what keeps the
    // value from being re-scaled (see the INVARIANT of `domain::transaction`).
    let canonical_amount = money_print(amount);

    // The counterparty slot stays empty: `doc/architecture/data-files.md`,
    // section "`transactions.csv`", documents the counterparty column as the
    // name "as recognized by the importer", and the `counterparty` field of
    // `crate::domain::transaction::Transaction` documents it as "empty when
    // unknown". This importer recognizes no counterparty, so nothing goes in;
    // the description is not copied here (user decision I2).
    let counterparty = String::new();
    let built = match transaction_from_parts(
        "",
        &date,
        &canonical_amount,
        CURRENCY,
        &description,
        &counterparty,
        source,
    ) {
        Err(reason) => {
            return Err(format!("rejected row: {} ({reason:?})", describe_row(row)));
        }
        Ok(record) => record,
    };

    // Decision 7: the provisional base id of the record as built, never an
    // occurrence-suffixed id (that suffix needs the ids already on file).
    let base = transaction_base_id(&built);
    let mut record = built;
    record.id = base;
    return Ok(record);
}

/// The row as read (the row-start line's tokens joined by single spaces),
/// carried into a warning so a reviewer can find the row.
fn describe_row(row: &PendingRow) -> String {
    let mut shown: Vec<&str> = Vec::new();
    shown.push(row.bu_tag.as_str());
    shown.push(row.wert.as_str());
    for part in row.parts.iter() {
        shown.push(part.as_str());
    }
    if !row.amount_token.is_empty() {
        shown.push(row.amount_token.as_str());
    }
    if !row.letter.is_empty() {
        shown.push(row.letter.as_str());
    }
    return shown.join(" ");
}

/// Locate `testdata/` relative to the test's working directory.
///
/// Copied from the same pattern `crate::technical::id`,
/// `crate::technical::pdf_text`, `crate::technical::parse_bank_a` and
/// `crate::technical::parse_bank_b` use (and kept private to this module):
/// `cargo test` runs the test binary with the package root (`core/`) as its
/// working directory, so the fixture directory sits one level up.
#[cfg(test)]
fn find_testdata_dir() -> std::path::PathBuf {
    let start = std::env::current_dir().unwrap_or(std::path::PathBuf::new());
    let mut dir = start;
    loop {
        let candidate = dir.join("testdata");
        if candidate.is_dir() {
            return candidate;
        }
        match dir.parent() {
            None => {
                panic!(
                    "parse_bank_gls tests cannot find testdata relative to the test's working directory"
                );
            }
            Some(parent) => {
                dir = parent.to_path_buf();
            }
        }
    }
}

/// The extracted text of `testdata/gls.pdf`, extracted per test that needs it
/// (the fixtures are read, never written).
#[cfg(test)]
fn fixture_gls_text() -> String {
    let path = find_testdata_dir().join("gls.pdf");
    match extract_text(&path) {
        Err(reason) => {
            panic!("pdftotext must extract the fixture gls.pdf, got {reason:?}");
        }
        Ok(text) => text,
    }
}

#[test]
fn fixture_gls_exact() {
    // Every transaction of `testdata/gls.pdf` with exact amounts, dates,
    // descriptions and provisional ids (the ids verified by sha256 over
    // `date|amount-minor-units|EUR|description||gls.pdf` with an EMPTY
    // counterparty slot, user decision I2). The one row of the fixture whose
    // amount is corrupt is a warning, asserted separately below.
    let text = fixture_gls_text();
    let report = parse_bank_gls_text(&text, "gls.pdf");
    // The fixture carries exactly ONE warning-inducing row (the `FOO,BAR`
    // amount, pinned by name in the next test); every other line is clean.
    assert!(
        report.warnings.len() == 1 && report.warnings[0].text.contains("FOO,BAR"),
        "expected exactly the one fixture warning, got {:?}",
        report.warnings
    );
    assert!(
        report.transactions.len() == 11,
        "expected eleven rows, got {:?}",
        report.transactions
    );

    // The amounts in the order the statement prints them: `S` lands negative
    // (debit), `H` lands positive (credit).
    let amounts: Vec<i64> = report
        .transactions
        .iter()
        .map(|row| row.money.amount)
        .collect();
    assert!(
        amounts
            == [
                -2457, -1575, -42500, -3120, 18000, -2750, 215000, -5000, 965, 350, -1490
            ],
        "amounts: {amounts:?}"
    );

    // The dates: the three DECEMBER rows of this JANUARY statement rolled back
    // to 2024 (module header, year-inference rule), the January rows stay
    // 2025. No year is ever guessed beyond the statement period.
    let dates: Vec<&str> = report
        .transactions
        .iter()
        .map(|row| row.date.as_str())
        .collect();
    assert!(
        dates
            == [
                "2024-12-03",
                "2024-12-05",
                "2024-12-15",
                "2025-01-02",
                "2025-01-06",
                "2025-01-10",
                "2025-01-15",
                "2025-01-24",
                "2025-01-26",
                "2025-01-28",
                "2025-01-29",
            ],
        "dates: {dates:?}"
    );

    // The descriptions: Buchungstext plus the printed PN token, the wrapped
    // continuation lines folded in with single spaces (and NO re-hyphenation
    // of the mid-word `Eink` + `auf bei` split), the amount and direction
    // letter cut off, the `Wert` column dropped.
    let descriptions: Vec<&str> = report
        .transactions
        .iter()
        .map(|row| row.description.as_str())
        .collect();
    assert!(
        descriptions
            == [
                "Basislastschrift PN:0815 Flixnet Payments S.a r.l. et Cie S.C.A Ihr Einkauf bei Acme Games Ltd EREF: 08154711000000",
                "Kartenzahlung girocard PN:0815 GRUENMARKT SAGT DANKE Gruenmarkt/Filiale 12/Beispielfurt/DE",
                "Dauerauftragsbelast Vermieter Fix GmbH Miete /*DA-2* IBAN: DE00000000001234567890 BIC: FAKEDEMMXXX",
                "Kartenzahlung girocard PN:0815 KAUFHAUS DANKT SCHOEN Kaufhauscenter/Fil. 4/Beispielfurt/DE",
                "Überweisungsgutschr. FixArbeit Fixgeber Monatsbeitrag Rückzahlung Fixlosung",
                "Überweisungsauftrag PN:0815 Eink auf bei Fixshop Hobbly GmbH ZWECK SPENDE E.V.",
                "Lohn/Gehalt/Rente FIX ARBEIT FixAGEBER Abrechnung 01/2025",
                "Auszahlung girocard",
                "Retouren",
                "Dividende Mitglied",
                "Kartenzahlung Debit MC PN:0815 FIXSHOP STORE FIXMARKT",
            ],
        "descriptions: {descriptions:?}"
    );

    // User decision I2 (supersedes planning decision 18): this importer
    // recognizes no counterparty, so the slot is empty on every row.
    for row in &report.transactions {
        assert!(
            row.counterparty == *"",
            "counterparty must stay empty: {:?}",
            row
        );
        assert!(row.money.currency == "EUR");
        assert!(row.source == "gls.pdf");
    }

    // The provisional ids: the base id of the fields THIS parser produced
    // (verified by sha256 with an empty counterparty slot). No occurrence
    // suffix is ever invented here.
    let ids: Vec<&str> = report
        .transactions
        .iter()
        .map(|row| row.id.as_str())
        .collect();
    assert!(
        ids == [
            "9a120531cb",
            "4bfd6dacdf",
            "da409c28c5",
            "abd0367638",
            "e7e47a8577",
            "6e4472985e",
            "1fe31e3e37",
            "71f49be276",
            "28a76bd7ed",
            "3419a0e757",
            "eefdab39da",
        ],
        "ids: {ids:?}"
    );
    for row in &report.transactions {
        assert!(
            row.id == transaction_base_id(row),
            "the id must be the provisional base id of the record: {:?}",
            row.id
        );
        assert!(
            !row.id.contains("#"),
            "no occurrence suffix here: {:?}",
            row.id
        );
    }
}

#[test]
fn fixture_gls_warning_row_is_named_by_line() {
    // The fixture's `20.01. Basislastschrift PN:0815 FOO,BAR S` row: the bad
    // amount token is a typed warning naming the row-start line, and exactly
    // the ELEVEN good rows survive.
    let text = fixture_gls_text();
    let mut warning_line = 0;
    let mut seen = 0;
    for (number, line) in text.lines().enumerate() {
        if line.contains("FOO,BAR") {
            warning_line = number + 1;
            seen += 1;
        }
    }
    assert!(seen == 1, "the fixture carries exactly one bad row");
    assert!(warning_line > 0);

    let report = parse_bank_gls_text(&text, "gls.pdf");
    assert!(
        report.transactions.len() == 11,
        "the bad row is dropped, the rest survives: {:?}",
        report.transactions.len()
    );
    assert!(
        report.warnings.len() == 1,
        "expected exactly one warning, got {:?}",
        report.warnings
    );
    assert!(
        report.warnings[0].line == warning_line,
        "the warning names the row-start line: {:?}",
        report.warnings[0]
    );
    assert!(
        report.warnings[0].text.contains("FOO,BAR"),
        "the warning carries the row: {:?}",
        report.warnings[0]
    );
}

/// The embedded sample the pure-text tests parse against: the fixture layout
/// in miniature, so the rules (year roll, folding, skips) are pinned without
/// depending on the fixture bytes.
#[cfg(test)]
const SAMPLE_STATEMENT: &str = "GLS Gemeinschaftsbank eG\n\
            44774 Bochum - Tel: +49 1234 567890\n\
            www.gls.de\n\
            Kontokorrent\n\
            EUR-Konto          Kontonummer 1234567890\n\
            Kontoauszug                    Nr.      1/2025\n\
            erstellt am 31.01.2025   22:55    Blatt      1 von 2\n\
\n\
            Bu-Tag    Wert      Vorgang\n\
     alter Kontostand vom 30.12.2024                    12.345,67 H\n\
15.12. 15.12. Dauerauftragsbelast            500,00 S\n\
              Vermieter Fix GmbH\n\
02.01. 02.02. Kartenzahlung girocard PN:931     12,99 S\n\
              KRIMKRAM KRAMLADEN\n\
              30.12.2024 um 18:01 Uhr\n\
\n\
     uebertrag\n\
4967\n\
000\n\
K00082341\n\
5M     Bitte beachten Sie die Hinweise\n";

#[test]
fn year_rolls_back_for_december_rows_of_a_january_statement() {
    // The pinned rule: the statement's `erstellt am 31.01.2025` anchor is the
    // period END, so a `15.12.` row (after that end by month/day) belongs to
    // the PREVIOUS year, while a `02.01.` row belongs to the anchor's year.
    // The `15.12. 15.12.` pairing and the `Wert`-column drop mean the stored
    // date is the `Bu-Tag` only.
    let report = parse_bank_gls_text(SAMPLE_STATEMENT, "sample_gls.pdf");
    assert!(
        report.warnings.is_empty(),
        "the sample is a clean statement, warnings: {:?}",
        report.warnings
    );
    assert!(report.transactions.len() == 2, "{:?}", report.transactions);
    assert!(report.transactions[0].date == "2024-12-15");
    assert!(report.transactions[1].date == "2025-01-02");
    assert!(report.transactions[0].money.amount == -50000);
    assert!(report.transactions[1].money.amount == -1299);
    // The continuation lines fold into the description ...
    assert!(report.transactions[0].description == "Dauerauftragsbelast Vermieter Fix GmbH");
    // ... including wrapped full `DD.MM.YYYY` text (never a row: its first
    // token is not `DD.MM.`), joined with single spaces.
    assert!(
        report.transactions[1].description
            == "Kartenzahlung girocard PN:931 KRIMKRAM KRAMLADEN 30.12.2024 um 18:01 Uhr"
    );
}

#[test]
fn year_fallback_rolls_forward_from_the_opening_anchor() {
    // Without an `erstellt am` line the `alter Kontostand vom 30.12.2024`
    // anchor alone decides: a `02.01.` row BEFORE the period's first day by
    // month/day belongs to the NEXT year (the period crosses the year end), a
    // `31.12.` row at or after it stays in the anchor's own year. Rows more
    // than a handbreadth BEFORE the opening date are the acknowledged gap of
    // the fallback (no end anchor is on file to roll them back against); the
    // primary `erstellt am` anchor is what real statements carry.
    let text = "GLS Gemeinschaftsbank eG\n\
                 alter Kontostand vom 30.12.2024   100,00 H\n\
                 02.01. 02.01. Lohn/Gehalt/Rente   2.400,00 H\n\
                 31.12. 31.12. Retouren            12,34 H\n";
    let report = parse_bank_gls_text(text, "fallback_gls.pdf");
    assert!(
        report.warnings.is_empty(),
        "warnings: {:?}",
        report.warnings
    );
    assert!(report.transactions.len() == 2);
    assert!(report.transactions[0].date == "2025-01-02");
    assert!(report.transactions[1].date == "2024-12-31");
    assert!(report.transactions[0].money.amount == 240000);
    assert!(report.transactions[1].money.amount == 1234);
}

#[test]
fn missing_period_anchor_warns_and_drops_the_rows() {
    // No `erstellt am` and no `alter Kontostand vom` line: the year cannot be
    // told, and NO row is silently dated — each candidate row is a warning.
    let text = "GLS Gemeinschaftsbank eG\n\
                 02.01. 02.01. Retouren 12,34 H\n";
    let report = parse_bank_gls_text(text, "noanchor_gls.pdf");
    assert!(report.transactions.is_empty(), "{:?}", report.transactions);
    assert!(report.warnings.len() == 1, "{:?}", report.warnings);
    assert!(report.warnings[0].line == 2, "{:?}", report.warnings[0]);
    assert!(
        report.warnings[0].text.contains("anchor"),
        "{:?}",
        report.warnings[0]
    );
}

#[test]
fn direction_letters_decide_the_sign_redundant_sign_loses() {
    // `S` (debit/Soll) lands negative, `H` (credit/Haben) positive; a printed
    // minus on the amount token is overridden by the direction letter.
    let text = "GLS Gemeinschaftsbank eG\n\
                erstellt am 31.01.2025\n\
                05.01. 05.01. Erstes S 42,00 H\n\
                06.01. 06.01. Zweites S -13,00 S\n\
                07.01. 07.01. Drittes H 7,00 S\n";
    let report = parse_bank_gls_text(text, "signs_gls.pdf");
    assert!(
        report.warnings.is_empty(),
        "warnings: {:?}",
        report.warnings
    );
    let amounts: Vec<i64> = report
        .transactions
        .iter()
        .map(|row| row.money.amount)
        .collect();
    assert!(amounts == [4200, -1300, -700], "amounts: {amounts:?}");
}

#[test]
fn page_debris_never_folds_into_a_description() {
    // The page-boundary lines (`alter Kontostand`, `neuer Kontostand`,
    // `Übertrag ... Blatt`, `Bitte beachten ...`) and the bare printer marks
    // close the open row: the wrapped text BEFORE them keeps the description,
    // nothing after it joins it.
    let text = "GLS Gemeinschaftsbank eG\n\
                erstellt am 31.01.2025\n\
                05.01. 05.01. Kartenzahlung girocard 7,50 S\n\
                         Zeile eins\n\
                neuer Kontostand vom 31.01.2025   99.999,99 H\n\
                Debris line outside the row block\n\
                4967\n";
    let report = parse_bank_gls_text(text, "debris_gls.pdf");
    assert!(
        report.warnings.is_empty(),
        "warnings: {:?}",
        report.warnings
    );
    assert!(report.transactions.len() == 1, "{:?}", report.transactions);
    assert!(
        report.transactions[0].description == "Kartenzahlung girocard Zeile eins",
        "{:?}",
        report.transactions[0]
    );
}

#[test]
fn broken_variant_warns_and_keeps_rows() {
    // The layout with one corrupted amount row: the row is reported and
    // dropped, the rest of the statement survives (same policy as the sibling
    // parsers).
    let text = "GLS Gemeinschaftsbank eG\n\
                erstellt am 31.01.2025\n\
                05.01. 05.01. Kartenzahlung girocard 7,50 S\n\
                06.01. 06.01. Basislastschrift PN:931 FOO,BAR S\n\
                07.01. 07.01. Lohn/Gehalt/Rente 1.000,00 H\n";
    let report = parse_bank_gls_text(text, "broken_gls.pdf");
    assert!(
        report.transactions.len() == 2,
        "expected two rows, got {:?}",
        report.transactions
    );
    assert!(
        report.warnings.len() == 1,
        "expected exactly one warning, got {:?}",
        report.warnings
    );
    assert!(report.warnings[0].line == 4, "{:?}", report.warnings[0]);
    assert!(
        report.warnings[0].text.contains("FOO,BAR"),
        "the warning must carry the row: {:?}",
        report.warnings[0]
    );
    let amounts: Vec<i64> = report
        .transactions
        .iter()
        .map(|row| row.money.amount)
        .collect();
    assert!(amounts == [-750, 100000], "amounts: {amounts:?}");
    for row in &report.transactions {
        assert!(
            row.counterparty == *"",
            "counterparty must stay empty: {:?}",
            row
        );
    }
}

#[test]
fn missing_statement_marker_warns_but_still_parses() {
    // An unrecognizable statement is reported (line 0) and its rows are parsed
    // anyway (with the fallback anchor of the sample).
    let text = "Some other document\n\
                 alter Kontostand vom 30.12.2024 100,00 H\n\
                 31.12. 31.12. Retouren 12,34 H\n";
    let report = parse_bank_gls_text(text, "unknown_gls.pdf");
    assert!(
        report.warnings
            == [BankRowWarning {
                line: 0,
                text: "not a GLS statement".to_string()
            }]
    );
    assert!(report.transactions.len() == 1);
    assert!(report.transactions[0].money.amount == 1234);
    assert!(report.transactions[0].date == "2024-12-31");
    assert!(report.transactions[0].counterparty == *"");
}

/// The letter-spaced twin of `SAMPLE_STATEMENT`: the very anchor words of the
/// clean sample printed the way the real task-T16 statements print them —
/// every second glyph separated by a space (`G LS G e m e in s c h a f ts
/// b a n k e G`, `B u - Ta g`, `e rst ellt a m`). The ROW lines are NOT
/// spaced (the real statements do not space them, and the row grammar must
/// not be loosened).
#[cfg(test)]
const SAMPLE_STATEMENT_SPACED: &str = "G LS G e m e in s c h a f ts b a n k e G\n\
            44774 B o c hum - Te l: +49 1234 567890\n\
            www.gls .de\n\
            Ko n to k o rr e n t\n\
            K o n to a u s z u g                    Nr.      1/2025\n\
            e rst ellt a m 31.01.2025   22:55    Blatt      1 von 1\n\
            B u - Ta g    W e rt      V o r g a n g\n\
            a lter Ko n tostand vom 30.12.2024                    12.345,67 H\n\
15.12. 15.12. Dauerauftragsbelast            500,00 S\n\
              Vermieter Fix GmbH\n\
02.01. 02.02. Kartenzahlung girocard PN:931     12,99 S\n\
              KRIMKRAM KRAMLADEN\n\
5M      B itte bea c hten S ie die Hinweise\n";

#[test]
fn letter_spaced_marker_is_recognized_and_the_rows_parse() {
    // Task T16, the whole point of the normalization: the SAME statement the
    // clean sample parses, printed with letter-spaced header words — the
    // marker is RECOGNIZED (no line-0 warning) and every row lands exactly
    // like it does in the clean twin.
    let report = parse_bank_gls_text(SAMPLE_STATEMENT_SPACED, "sample_gls_spaced.pdf");
    assert!(
        report.warnings.is_empty(),
        "the spaced marker, anchors and structural lines are all recognized, warnings: {:?}",
        report.warnings
    );
    assert!(report.transactions.len() == 2, "{:?}", report.transactions);
    assert!(report.transactions[0].date == "2024-12-15");
    assert!(report.transactions[1].date == "2025-01-02");
    assert!(report.transactions[0].money.amount == -50000);
    assert!(report.transactions[1].money.amount == -1299);
    assert!(report.transactions[0].description == "Dauerauftragsbelast Vermieter Fix GmbH");
    assert!(
        report.transactions[1].description == "Kartenzahlung girocard PN:931 KRIMKRAM KRAMLADEN"
    );
}

#[test]
fn a_spaced_umlaut_before_the_anchor_keeps_the_whole_date() {
    // T16 review MEDIUM pinned: the compact remap conflated BYTES with
    // CHARS — with one non-ASCII character (`ö`, two bytes) before the
    // compact-matched anchor, the old code returned the tail TWO
    // CHARACTERS too early and the strict `domain::date::parse` silently
    // missed the anchor. The umlaut sits BEFORE the spaced anchor here.
    let line = "Kö nö e rst ellt am 31.03.2025";
    assert!(
        find_anchor(line, CREATED_ANCHOR) == Some("2025-03-31".to_string()),
        "anchor tail was cut: {:?}",
        find_anchor(line, CREATED_ANCHOR)
    );
}

#[test]
fn letter_spaced_anchors_still_infer_the_year() {
    // Both year-inference anchors, spaced out: the `e rst ellt a m` anchor
    // rolls the `15.12.` row back, the `a lter Ko n tostand vom` fallback
    // anchor (with NO created line at all) rolls the `02.01.` row forward.
    let report = parse_bank_gls_text(SAMPLE_STATEMENT_SPACED, "spaced_anchor.pdf");
    assert!(report.transactions[0].date == "2024-12-15");
    let fallback = "G LS G e m e in s c h a f ts b a n k e G\n\
                    a lter Ko n tostand vom 30.12.2024   100,00 H\n\
                    02.01. 02.01. Lohn/Gehalt/Rente   2.400,00 H\n";
    let report = parse_bank_gls_text(fallback, "fallback_gls_spaced.pdf");
    assert!(
        report.warnings.is_empty(),
        "warnings: {:?}",
        report.warnings
    );
    assert!(report.transactions.len() == 1);
    assert!(report.transactions[0].date == "2025-01-02");
}

#[test]
fn letter_spaced_structural_lines_close_rows_and_never_fold() {
    // The spaced `B u - Ta g` table header, the spaced balance line and the
    // spaced `5M   B itte bea c hten S ie ...` note: structural (they close
    // the open row) and NEVER folded into a description.
    let text = "G LS G e m e in s c h a f ts b a n k e G\n\
                erstellt am 31.01.2025\n\
                05.01. 05.01. Kartenzahlung girocard 7,50 S\n\
                         Zeile eins\n\
                n eue r Ko n tostand vom 31.01.2025   99,99 H\n\
                Debris line outside the row block\n\
                5M      B itte bea c hten S ie die Hinweise\n";
    let report = parse_bank_gls_text(text, "spaced_debris_gls.pdf");
    assert!(
        report.warnings.is_empty(),
        "warnings: {:?}",
        report.warnings
    );
    assert!(report.transactions.len() == 1, "{:?}", report.transactions);
    assert!(
        report.transactions[0].description == "Kartenzahlung girocard Zeile eins",
        "{:?}",
        report.transactions[0]
    );
}

#[test]
fn letter_spaced_text_never_joins_a_split_row_tail() {
    // The row grammar stays EXACTLY as strict as before: the amount token
    // and the direction letter are the row line's LAST TWO tokens, and a
    // split amount is NOT re-joined by any normalization. `500,0 0 S` lands
    // on the value of the token pair that IS the tail (0,00 here — the
    // `500,0` fragment simply belongs to the description), proving the
    // amount was never read across the space.
    let text = "GLS Gemeinschaftsbank eG\n\
                erstellt am 31.01.2025\n\
                05.01. 05.01. Kartenzahlung girocard 500,0 0 S\n";
    let report = parse_bank_gls_text(text, "split_tail_gls.pdf");
    assert!(report.transactions.len() == 1, "{:?}", report.transactions);
    let amount = report.transactions[0].money.amount;
    assert!(
        amount != -50000,
        "the split amount must not be joined: {amount}"
    );
    assert!(amount == 0, "the tail pair decides: {amount}");
    // A row date split apart is no row at all (the shape check is per-token,
    // never across a space).
    let text = "GLS Gemeinschaftsbank eG\n\
                erstellt am 31.01.2025\n\
                1 5.12. 15.12. Dauerauftragsbelast 500,00 S\n";
    let report = parse_bank_gls_text(text, "split_date_gls.pdf");
    assert!(report.transactions.is_empty(), "{:?}", report.transactions);
}

#[test]
fn spaced_marker_normalization_never_claims_a_foreign_statement() {
    // False-positive safety UNDER normalization: a bank A-ish and a bank
    // B-ish first line, spaced out however, still do NOT normalize to the
    // GLS marker — the line-0 warning stands and the rows keep parsing
    // (the sibling-parser policy: unrecognizable, parsed anyway).
    let text = "B a nk A A G -- Account Statement\n\
                alter Kontostand vom 30.12.2024 100,00 H\n\
                31.12. 31.12. Retouren 12,34 H\n";
    let report = parse_bank_gls_text(text, "foreign_gls.pdf");
    assert!(
        report.warnings.len() == 1 && report.warnings[0].line == 0,
        "{:?}",
        report.warnings
    );
    assert!(report.transactions.len() == 1);
}

#[test]
fn fixture_gls_spaced_parses_end_to_end() {
    // The synthetic spaced fixture, through the PRODUCTION reader: four
    // rows, exact amounts, dates and descriptions, NO warning at all (the
    // spaced marker, anchors and structural lines are all recognized).
    let path = find_testdata_dir().join("gls_spaced.pdf");
    let report = match parse_bank_gls(&path, "gls_spaced.pdf") {
        Err(reason) => {
            panic!("the fixture gls_spaced.pdf must parse, got {reason:?}");
        }
        Ok(report) => report,
    };
    assert!(
        report.warnings.is_empty(),
        "the spaced fixture is clean, warnings: {:?}",
        report.warnings
    );
    assert!(report.transactions.len() == 4, "{:?}", report.transactions);
    let amounts: Vec<i64> = report
        .transactions
        .iter()
        .map(|row| row.money.amount)
        .collect();
    assert!(
        amounts == [-2990, -1975, 125000, -1275],
        "amounts: {amounts:?}"
    );
    let dates: Vec<&str> = report
        .transactions
        .iter()
        .map(|row| row.date.as_str())
        .collect();
    assert!(
        dates == ["2025-03-04", "2025-03-07", "2025-03-12", "2025-03-20"],
        "dates: {dates:?}"
    );
    let descriptions: Vec<&str> = report
        .transactions
        .iter()
        .map(|row| row.description.as_str())
        .collect();
    assert!(
        descriptions
            == [
                "Basislastschrift PN:0815 Fixversicherung a.G. des Beispielvereins Beitrag 03/2025 EREF: 08150000000001",
                "Dauerauftragsbelast Beispiele Verlag GmbH Zeitschrift /*DA-1*/",
                "Überweisungsgutschr. Fixarbeit Geber GmbH Monatslohn",
                "Kartenzahlung girocard PN:0815 Beispielmarkt/Fil. 7/Beispielfurt/DE",
            ],
        "descriptions: {descriptions:?}"
    );
    for row in &report.transactions {
        assert!(row.counterparty == *"");
        assert!(row.money.currency == "EUR");
        assert!(row.source == "gls_spaced.pdf");
        assert!(row.id == transaction_base_id(row));
    }
}

#[test]
fn impossible_calendar_date_on_a_candidate_row_warns() {
    // The shape check accepts `DD.MM.`, so only an impossible calendar date
    // (the inferred year's February 29) reaches `domain::date` and turns into
    // a warning instead of a panic.
    let text = "GLS Gemeinschaftsbank eG\n\
                erstellt am 31.03.2025\n\
                29.02. 29.02. Lohn/Gehalt/Rente 100,00 H\n\
                27.02. 27.02. Retouren 1,00 H\n";
    let report = parse_bank_gls_text(text, "impossible_gls.pdf");
    assert!(
        report.transactions.len() == 1,
        "the impossible date row is dropped: {:?}",
        report.transactions
    );
    assert!(report.warnings.len() == 1);
    assert!(report.warnings[0].line == 3, "{:?}", report.warnings[0]);
    assert!(report.transactions[0].date == "2025-02-27");
    assert!(report.transactions[0].counterparty == *"");
}

#[test]
fn header_and_balance_lines_never_yield_transactions() {
    // The statement header, the account holder block, the `Bu-Tag` table
    // header, both balance lines and the running-total (`Übertrag`) lines are
    // never rows — above all none of their amounts becomes one.
    let text = fixture_gls_text();
    let report = parse_bank_gls_text(&text, "gls.pdf");
    for row in &report.transactions {
        assert!(
            row.money.amount != 1234567
                && row.money.amount != 1188035
                && row.money.amount != 1409990,
            "a balance or running-total amount must not become a transaction: {:?}",
            row
        );
    }
    for row in &report.transactions {
        assert!(
            !row.description.contains("Kontostand")
                && !row.description.contains("Übertrag")
                && !row.description.contains("Bitte beachten"),
            "no structural line may fold into a description: {:?}",
            row
        );
    }
}

#[test]
fn twice_identical() {
    // The parser is a pure function: no id, no counter and no clock enters the
    // record, so a second run on the same text is byte-identical.
    let text = fixture_gls_text();
    let first = parse_bank_gls_text(&text, "gls.pdf");
    let second = parse_bank_gls_text(&text, "gls.pdf");
    assert!(first.transactions == second.transactions);
    assert!(first.warnings == second.warnings);
}

#[test]
fn the_wrapper_reads_a_pdf_file() {
    // The production entry point: same report as the pure text parser, and a
    // missing file is the typed error of plan item 4.1 rather than a panic.
    let path = find_testdata_dir().join("gls.pdf");
    let from_file = match parse_bank_gls(&path, "gls.pdf") {
        Err(reason) => {
            panic!("the fixture gls.pdf must parse, got {reason:?}");
        }
        Ok(report) => report,
    };
    let from_text = parse_bank_gls_text(&fixture_gls_text(), "gls.pdf");
    assert!(from_file == from_text);

    let missing = find_testdata_dir().join("does-not-exist-gls.pdf");
    match parse_bank_gls(&missing, "does-not-exist-gls.pdf") {
        Err(PdfTextError::Failed(_)) => {}
        other => {
            panic!("a missing PDF file must be a typed Failed error, got {other:?}");
        }
    }
}
