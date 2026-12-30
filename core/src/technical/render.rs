//! Rendering analysis tables as Markdown and HTML — plan item 5.6, the output
//! half of requirement 005 (`doc/architecture/architecture.md`, "Document
//! Generation": "Renders analysis results as Markdown and HTML natively;
//! delegates PDF and
//! ODS to the external converters").
//!
//! The module is ONE contract: a [`crate::domain::result::Table`] in, a text
//! format out. It performs no I/O, reads no store, calls no clock — a table
//! renders identically for as long as it exists (Q1). Which table to analyse
//! and where the text goes are the callers' business (plan 5.7 and 5.8); this
//! side never parses anything either, so the module is a pure `Table → String`
//! mapping in both directions of thought.
//!
//! MONEY NEVER RENDERS HERE: a [`crate::domain::result::Cell::Money`] cell
//! holds `i64` minor units and is formatted by exactly one function,
//! [`crate::domain::money::print_with_currency`] (planning decision 11; plan 5.6: "long
//! numbers formatted per the currency format of 1.1"). Counts render as their
//! digits, dates and text verbatim apart from the escaping rules below.
//!
//! ESCAPING, both formats, is the load-bearing part:
//! - Markdown cell text is ONE table cell of one row, so `\r` and `\n` become
//!   spaces (a `\r\n` pair becomes a single space), then a literal `\` is
//!   doubled, then a literal `|` is backslash-escaped — in that order, because
//!   escaping the pipe first would escape the backslash the escaping adds and
//!   double the escape. A cell holding `A|B` must not conjure a phantom
//!   column (test `markdown_escapes_pipe_in_cell_and_header`).
//!   THE LIMIT of that escaping: it neutralizes `|`, `\` and the newlines
//!   ONLY. Every other markdown inline syntax — a backtick, `*`, `_`, a
//!   `[](...)` link — passes through UNESCAPED, so cell text containing it
//!   stays one cell (the pipe cannot split it) but MAY re-parse differently
//!   when the document is read back: emphasis or code spans form inside the
//!   cell. This is documented, not fixed: the Phase-5 brief pinned exactly
//!   this escaping set, and analysis descriptions come from the store, where
//!   no reader is expected to re-parse the report as markdown.
//! - HTML text escapes `&`, `<` and `>` (never `|`, which is not special in
//!   HTML), so markup in a cell stays data (test
//!   `html_escapes_angle_and_ampersand`).
//!
//! A table with no rows renders its header only, in both formats: the Markdown
//! header row plus the `|---|` delimiter row and nothing else, the HTML
//! fragment with `<thead>` and no `<tbody>` (plan 5.1 "header only"). A
//! document title is an H1 (Markdown) or `<title>` plus `<h1>` (HTML); each
//! table names itself with its own `name` as an H2 / `<h2>`, because a
//! document can hold several tables and they must stay distinguishable.
//!
//! The HTML document form is a COMPLETE document (`<!DOCTYPE html>` …
//! `</html>`), because plan 5.7 hands it to LibreOffice when converting to
//! PDF/ODS. Which dev-dependencies verify all of this, and why they are
//! test-only, is recorded in the commit that added them (planning decision 23;
//! Phase-5 decision D-F: parsing the output with `pulldown-cmark` and
//! `quick-xml` beats a hand-rolled checker).

use crate::domain::money;
use crate::domain::result;
use crate::domain::result::Cell;

/// The text of one cell, the shared rendering of every cell kind under both
/// output formats: money is [`crate::domain::money::print_with_currency`] and
/// nothing else (planning decision 11), a count is its decimal digits, a date
/// and any other text are carried verbatim. The format-specific escaping is
/// applied on top by the renderers, never here.
fn cell_text(cell: &Cell) -> String {
    return match cell {
        Cell::Money(amount) => money::print_with_currency(*amount, "EUR"),
        Cell::Count(count) => count.to_string(),
        Cell::Date(text) => text.clone(),
        Cell::Text(text) => text.clone(),
    };
}

/// Make a piece of text one safe Markdown table-cell segment. The escaping is
/// the WHOLE contract and it is limited: `|`, `\` and the newlines are
/// neutralized, NOTHING else — other markdown inline syntax (backtick, `*`
/// and `_` emphasis, `[](...)` links) passes through and may re-parse
/// differently in the rendered cell (see the module doc).
///
/// In order: `\r\n` (and any lone `\r` or `\n`) become a single space — a
/// newline inside a cell must not split the row — then every literal `\` is
/// doubled, then every literal `|` is backslash-escaped. The order matters:
/// escaping `|` first would double the escaping backslash afterwards.
fn escape_markdown(text: &str) -> String {
    let one_line = text
        .replace("\r\n", " ")
        .replace('\r', " ")
        .replace('\n', " ");
    let escaped_backslashes = one_line.replace('\\', "\\\\");
    return escaped_backslashes.replace('|', "\\|");
}

/// Make a piece of text safe inside HTML character data: `&`, `<` and `>` are
/// escaped, `|` deliberately is not (it is not special in HTML).
fn escape_html(text: &str) -> String {
    let ampersands = text.replace('&', "&amp;");
    let open = ampersands.replace('<', "&lt;");
    return open.replace('>', "&gt;");
}

/// Render one table as a GitHub-pipe Markdown table: one line per row, no
/// alignment padding. The header comes from [`result::header`]. A zero-row
/// table emits the header line and the `|---|` delimiter line and nothing
/// else (plan 5.1 "header only"); both lines carry one segment per column, so
/// a degenerate column-less table is two short lines, not a panic.
pub fn markdown(table: &result::Table) -> String {
    let mut out = String::new();
    out.push('|');
    for name in result::header(table) {
        out.push(' ');
        out.push_str(&escape_markdown(&name));
        out.push_str(" |");
    }
    out.push('\n');
    out.push('|');
    for _ in table.columns.iter() {
        out.push_str("---|");
    }
    out.push('\n');
    for row in table.rows.iter() {
        out.push('|');
        for cell in row.iter() {
            out.push(' ');
            out.push_str(&escape_markdown(&cell_text(cell)));
            out.push_str(" |");
        }
        out.push('\n');
    }
    return out;
}

/// Render one table as an HTML `<table>` fragment: `<thead>` over the header,
/// then — only when the table has rows — a `<tbody>` of `<tr><td>` cells, and
/// `</table>`. A header-only table omits `<tbody>` entirely.
pub fn html(table: &result::Table) -> String {
    let mut out = String::from("<table>\n");
    out.push_str("<thead><tr>");
    for name in result::header(table) {
        out.push_str("<th>");
        out.push_str(&escape_html(&name));
        out.push_str("</th>");
    }
    out.push_str("</tr></thead>\n");
    if !result::is_empty(table) {
        out.push_str("<tbody>");
        for row in table.rows.iter() {
            out.push_str("<tr>");
            for cell in row.iter() {
                out.push_str("<td>");
                out.push_str(&escape_html(&cell_text(cell)));
                out.push_str("</td>");
            }
            out.push_str("</tr>");
        }
        out.push_str("</tbody>\n");
    }
    out.push_str("</table>");
    return out;
}

/// A Markdown document: the title as a level-1 heading, then one level-2
/// heading per table — the table's OWN [`result::Table::name`], while the
/// `title` argument names only the document — followed by [`markdown`] of
/// that table. An empty table list is the title line alone.
pub fn markdown_document(title: &str, tables: &[&result::Table]) -> String {
    let mut out = format!("# {title}\n\n");
    for table in tables {
        out.push_str(&format!("## {}\n\n{}\n\n", table.name, markdown(table)));
    }
    return out;
}

/// A COMPLETE HTML document (plan 5.7 feeds it to LibreOffice, so it must be
/// a document, not a fragment): doctype, `<head>` with the escaped title, a
/// `<body>` holding an `<h1>` for the document title and, per table, an
/// `<h2>` carrying the table's own [`result::Table::name`] followed by
/// [`html`] of that table.
pub fn html_document(title: &str, tables: &[&result::Table]) -> String {
    let mut out = String::from("<!DOCTYPE html>\n<html>\n");
    out.push_str(&format!(
        "<head><meta charset=\"utf-8\"><title>{}</title></head>\n",
        escape_html(title)
    ));
    out.push_str("<body>\n");
    out.push_str(&format!("<h1>{}</h1>\n", escape_html(title)));
    for table in tables {
        out.push_str(&format!("<h2>{}</h2>\n", escape_html(&table.name)));
        out.push_str(&html(table));
        out.push('\n');
    }
    out.push_str("</body>\n</html>");
    return out;
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::result;
    use crate::domain::result::Kind;
    use pulldown_cmark::{Event, Options, Parser, Tag, TagEnd};
    use quick_xml::events::Event as XmlEvent;
    use quick_xml::reader::Reader;

    /// One Markdown table as parsed back: the header cells, then one Vec of
    /// cells per body row. Cell text concatenates the text events inside one
    /// cell, because a Markdown escape like `\|` can arrive in pieces.
    #[derive(Debug, Default)]
    struct ParsedTable {
        header: Vec<String>,
        body: Vec<Vec<String>>,
    }

    /// Parse `md` with table support enabled, collecting every heading text
    /// and every pipe table in order. A single-table fragment yields a
    /// one-element `tables` list.
    struct MarkdownParse {
        headings: Vec<String>,
        tables: Vec<ParsedTable>,
    }

    fn parse_markdown(md: &str) -> MarkdownParse {
        let parser = Parser::new_ext(md, Options::ENABLE_TABLES);
        let mut parsed = MarkdownParse {
            headings: Vec::new(),
            tables: Vec::new(),
        };
        let mut in_heading = false;
        let mut heading = String::new();
        let mut table: Option<ParsedTable> = None;
        let mut in_head = false;
        let mut cell = String::new();
        let mut row: Vec<String> = Vec::new();
        for event in parser {
            match event {
                Event::Start(Tag::Heading { .. }) => {
                    in_heading = true;
                    heading.clear();
                }
                Event::End(TagEnd::Heading(_)) => {
                    in_heading = false;
                    parsed.headings.push(heading.clone());
                }
                Event::Start(Tag::Table(_)) => {
                    table = Some(ParsedTable {
                        header: Vec::new(),
                        body: Vec::new(),
                    });
                }
                Event::End(TagEnd::Table) => {
                    parsed.tables.push(table.take().unwrap());
                }
                Event::Start(Tag::TableHead) => {
                    in_head = true;
                }
                Event::End(TagEnd::TableHead) => {
                    // pulldown-cmark 0.13 reports the header cells directly
                    // under TableHead, with no TableRow wrapper, so the head
                    // row's cells are handed over when the head closes.
                    let target = table.as_mut().unwrap();
                    target.header = row.clone();
                    row.clear();
                    in_head = false;
                }
                Event::Start(Tag::TableCell) => {
                    cell.clear();
                }
                Event::End(TagEnd::TableCell) => {
                    row.push(cell.clone());
                }
                Event::End(TagEnd::TableRow) => {
                    if !in_head {
                        let target = table.as_mut().unwrap();
                        target.body.push(row.clone());
                        row.clear();
                    }
                }
                Event::Text(text) | Event::Html(text) | Event::InlineHtml(text) => {
                    // A heading name like `biggest <spendings>` comes back in
                    // pieces: plain text plus an inline-HTML event for the
                    // angle-bracket run. The heading text is the concatenation.
                    if in_heading {
                        heading.push_str(&text);
                    } else {
                        cell.push_str(&text);
                    }
                }
                _ => {}
            }
        }
        return parsed;
    }

    /// Decode the character data of one `<td>` from a reader positioned just
    /// past its start event, consuming through its end tag. quick-xml 0.42
    /// reports `&amp;`-style references as their own events, so text events
    /// and reference events alike decode into one string.
    fn read_html_cell(reader: &mut Reader<&[u8]>) -> String {
        let mut text = String::new();
        loop {
            match reader.read_event().unwrap() {
                XmlEvent::End(end) => {
                    assert_eq!(end.local_name().as_ref(), "td");
                    return text;
                }
                XmlEvent::Text(t) => {
                    text.push_str(
                        &quick_xml::escape::unescape(&t.into_inner().into_owned()).unwrap(),
                    );
                }
                XmlEvent::GeneralRef(reference) => {
                    let name = reference.into_inner().into_owned();
                    let decoded = match name.as_str() {
                        "amp" => "&",
                        "lt" => "<",
                        "gt" => ">",
                        other => {
                            panic!("unexpected entity reference: {other}");
                        }
                    };
                    text.push_str(decoded);
                }
                other => {
                    panic!("expected text inside <td>, got {other:?}");
                }
            }
        }
    }

    /// Assert that every start tag of `document` has a matching end tag (a
    /// stack check), and return the decoded character data of every `<td>`.
    /// `<meta>` is an HTML void element — XML would demand `</meta>`, the one
    /// pinned line of the document shape cannot change — so it is the only
    /// start tag never pushed.
    fn html_td_texts(document: &str) -> Vec<String> {
        let mut reader = Reader::from_str(document);
        // <meta> is an HTML void element and the pinned document shape writes
        // it XML-incompletely; without this quick-xml itself insists on a
        // </meta> and refuses the document before any event arrives.
        reader.config_mut().check_end_names = false;
        let mut open: Vec<String> = Vec::new();
        let mut cells: Vec<String> = Vec::new();
        loop {
            match reader.read_event().unwrap() {
                XmlEvent::Start(start) => {
                    let name = start.local_name().into_inner().to_string();
                    if name == "td" {
                        cells.push(read_html_cell(&mut reader));
                    } else if name != "meta" {
                        open.push(name);
                    }
                }
                XmlEvent::End(end) => {
                    let name = end.local_name().into_inner().to_string();
                    let popped = open.pop();
                    assert!(
                        popped.is_some(),
                        "end tag </{name}> has no matching start tag"
                    );
                    assert_eq!(popped.unwrap(), name, "tag stack imbalance at </{name}>");
                }
                XmlEvent::Eof => {
                    break;
                }
                _ => {}
            }
        }
        assert!(open.is_empty(), "unclosed start tags: {open:?}");
        return cells;
    }

    #[test]
    fn markdown_escapes_pipe_in_cell_and_header() {
        let mut built = result::table("pipes", &[("a|b", Kind::Text)]);
        built.rows.push(vec![Cell::Text("A|B".to_string())]);
        let rendered = markdown(&built);
        assert_eq!(rendered, "| a\\|b |\n|---|\n| A\\|B |\n");

        let parsed = parse_markdown(&rendered);
        assert_eq!(parsed.tables.len(), 1);
        let table = &parsed.tables[0];
        // The phantom-column failure mode: still exactly one column.
        assert_eq!(table.header.len(), 1);
        assert_eq!(table.header[0], "a|b");
        assert_eq!(table.body.len(), 1);
        assert_eq!(table.body[0].len(), 1);
        assert_eq!(table.body[0][0], "A|B");
    }

    #[test]
    fn html_escapes_angle_and_ampersand() {
        let mut built = result::table("markup", &[("cell", Kind::Text)]);
        built.rows.push(vec![Cell::Text("<b>&x</b>".to_string())]);
        let fragment = html(&built);
        assert_eq!(
            fragment,
            "<table>\n<thead><tr><th>cell</th></tr></thead>\n<tbody><tr><td>&lt;b&gt;&amp;x&lt;/b&gt;</td></tr></tbody>\n</table>"
        );

        let mut reader = Reader::from_str(&fragment);
        let mut found: Vec<String> = Vec::new();
        loop {
            match reader.read_event().unwrap() {
                XmlEvent::Start(start) => {
                    if start.local_name().as_ref() == "td" {
                        found.push(read_html_cell(&mut reader));
                    }
                }
                XmlEvent::Eof => {
                    break;
                }
                _ => {}
            }
        }
        // The text content decodes back to exactly the cell that went in.
        assert_eq!(found, vec!["<b>&x</b>".to_string()]);
    }

    #[test]
    fn empty_table_renders_header_only_markdown() {
        let built = result::table(
            "cashflow",
            &[
                ("category", Kind::Text),
                ("income", Kind::Money),
                ("expense", Kind::Money),
                ("net", Kind::Money),
            ],
        );
        assert!(result::is_empty(&built));
        assert_eq!(
            markdown(&built),
            "| category | income | expense | net |\n|---|---|---|---|\n"
        );
    }

    #[test]
    fn empty_table_omits_the_body_in_html() {
        let built = result::table(
            "cashflow",
            &[
                ("category", Kind::Text),
                ("income", Kind::Money),
                ("expense", Kind::Money),
                ("net", Kind::Money),
            ],
        );
        let fragment = html(&built);
        assert!(fragment.contains("<thead>"));
        assert!(!fragment.contains("<tbody>"));
        // The header-only fragment is well-formed XML, header cells intact.
        let mut reader = Reader::from_str(&fragment);
        let mut headers: Vec<String> = Vec::new();
        loop {
            match reader.read_event().unwrap() {
                XmlEvent::Start(start) => {
                    if start.local_name().as_ref() == "th" {
                        match reader.read_event().unwrap() {
                            XmlEvent::Text(t) => {
                                headers.push(t.into_inner().into_owned());
                            }
                            other => {
                                panic!("expected text in <th>, got {other:?}");
                            }
                        }
                    }
                }
                XmlEvent::Eof => {
                    break;
                }
                _ => {}
            }
        }
        assert_eq!(headers, vec!["category", "income", "expense", "net"]);
    }

    #[test]
    fn money_cells_use_the_domain_format() {
        let mut built = result::table("money", &[("net", Kind::Money)]);
        built.rows.push(vec![Cell::Money(-123456)]);
        // Hand-pinned canonical numeric form of decision 1.1 — the domain's
        // own value-only `print`, never a renderer's invention.
        assert_eq!(
            crate::domain::money::print(-123456),
            "-1.234,56".to_string()
        );
        assert_eq!(markdown(&built), "| net |\n|---|\n| -1.234,56 € |\n");
        assert_eq!(
            html(&built),
            "<table>\n<thead><tr><th>net</th></tr></thead>\n<tbody><tr><td>-1.234,56 €</td></tr></tbody>\n</table>"
        );
    }

    #[test]
    fn html_document_is_well_formed_under_quick_xml() {
        let first = result::table("first table", &[("a|b", Kind::Text), ("net", Kind::Money)]);
        let mut second = result::table("second <table>", &[("cell", Kind::Text)]);
        second
            .rows
            .push(vec![Cell::Text("<script>evil & \"x\"".to_string())]);
        second.rows.push(vec![Cell::Text("plain".to_string())]);
        let document = html_document("Réport <x>", &[&first, &second]);

        // The stack check inside html_td_texts would fire on an imbalance;
        // markup and ampersands survive the trip back as data, not tags.
        let cells = html_td_texts(&document);
        assert_eq!(
            cells,
            vec!["<script>evil & \"x\"".to_string(), "plain".to_string(),]
        );
    }

    #[test]
    fn markdown_document_parses_back_to_the_same_cells() {
        let mut big = result::table(
            "biggest <spendings>",
            &[
                ("date", Kind::Date),
                ("amount", Kind::Money),
                ("note", Kind::Text),
            ],
        );
        big.rows.push(vec![
            Cell::Date("2024-01-24".to_string()),
            Cell::Money(-123456),
            Cell::Text("A|B \\ C".to_string()),
        ]);
        let empty = result::table("empty table", &[("emp|ty", Kind::Text)]);
        let document = markdown_document("Report <2024>", &[&big, &empty]);

        let parsed = parse_markdown(&document);
        // Headings: the document title first, then ONE heading per table name.
        assert_eq!(parsed.headings[0], "Report <2024>");
        assert_eq!(
            parsed.headings[1..],
            vec!["biggest <spendings>".to_string(), "empty table".to_string(),]
        );
        assert_eq!(parsed.tables.len(), 2);
        // Table one: header and cells equal the input — money compared after
        // money::print, text after the escaping it must survive.
        assert_eq!(parsed.tables[0].header, vec!["date", "amount", "note"]);
        assert_eq!(
            parsed.tables[0].body,
            vec![vec![
                "2024-01-24".to_string(),
                "-1.234,56 €".to_string(),
                "A|B \\ C".to_string(),
            ]]
        );
        // Table two: header only, and its header's pipe survived.
        assert_eq!(parsed.tables[1].header, vec!["emp|ty".to_string()]);
        assert!(parsed.tables[1].body.is_empty());
    }

    #[test]
    fn documents_have_no_missing_table_for_empty_list() {
        assert_eq!(markdown_document("t", &[]), "# t\n\n".to_string());
        let document = html_document("t", &[]);
        // Still parses as a document: the stack check sees balanced tags.
        assert!(html_td_texts(&document).is_empty());
    }

    #[test]
    fn count_and_date_cells_render_verbatim() {
        let mut built = result::table(
            "counts and dates",
            &[("n", Kind::Count), ("day", Kind::Date)],
        );
        built
            .rows
            .push(vec![Cell::Count(6), Cell::Date("2024-01-24".to_string())]);
        assert_eq!(
            markdown(&built),
            "| n | day |\n|---|---|\n| 6 | 2024-01-24 |\n"
        );
        assert_eq!(
            html(&built),
            "<table>\n<thead><tr><th>n</th><th>day</th></tr></thead>\n<tbody><tr><td>6</td><td>2024-01-24</td></tr></tbody>\n</table>"
        );
    }

    #[test]
    fn carriage_returns_become_spaces_in_markdown() {
        let mut built = result::table("lines", &[("cell", Kind::Text)]);
        built.rows.push(vec![Cell::Text("a\r\nb".to_string())]);
        let rendered = markdown(&built);
        // One row only, and the \r\n pair collapsed to a single space.
        assert_eq!(rendered, "| cell |\n|---|\n| a b |\n");
        // A lone \r and a lone \n each still become exactly one space.
        let mut mixed = result::table("more lines", &[("cell", Kind::Text)]);
        mixed.rows.push(vec![Cell::Text("a\rb\nc".to_string())]);
        assert_eq!(markdown(&mixed), "| cell |\n|---|\n| a b c |\n");
    }

    #[test]
    fn degenerate_columns_and_unrendered_html_pipes_survive() {
        // A hand-built table with NO columns and one row of zero cells: the
        // renderer must not panic, and the `|` an HTML cell may hold must
        // pass through untouched (it is not special in HTML).
        let degenerate = result::Table {
            name: "degenerate".to_string(),
            columns: Vec::<result::Column>::new(),
            rows: vec![Vec::<Cell>::new()],
        };
        assert_eq!(markdown(&degenerate), "|\n|\n|\n");
        let mut pipes = result::table("pipes", &[("cell", Kind::Text)]);
        pipes.rows.push(vec![Cell::Text("a|b".to_string())]);
        assert!(html(&pipes).contains("<td>a|b</td>"));
    }
}
