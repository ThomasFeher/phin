//! The annotation record: a note attached to a transaction, with provenance
//! and a confidence value.
//!
//! An annotation is what the mail side knows about a payment before the link
//! to a transaction is decided: the extracted text, the purchased items, the
//! mbox it came from, and how sure the automatic link is. Mail data never
//! creates a transaction (rule R002); it only ever produces annotations that
//! point at one.
//!
//! The CSV rendering (annotations.csv columns `id;ref;text;items;source;confidence`)
//! keeps `items` as one `|`-separated string, while the domain — and the JSON
//! plugin protocol — keep it as a list. [`crate::domain::annotation::from_parts`] reads
//! the CSV form, [`crate::domain::annotation::items_to_text`] writes it back.
//!
//! Inside `items` only, `\` is an escape character: `\|` denotes a literal `|`
//! and `\\` a literal `\`; every other sequence denotes itself (see
//! [`crate::domain::annotation::items_to_text`] and
//! [`crate::domain::annotation::from_parts`] — GitHub issue #6). No other column is
//! escaped: the outer CSV codec quotes `;` and `"`, and a `|` inside `text` or
//! `source` is harmless there because those columns never split on `|`.
//!
//! Confidence is stored as a plain `f64`. That is deliberate: confidence is a
//! bounded heuristic measure between 0 and 1, not money, so it never takes part
//! in an exact sum and never needs the `i64` minor-unit representation that
//! [`crate::domain::money`] uses. The plugin protocol already carries it as a JSON
//! decimal. A fixed-point integer representation was the alternative and was
//! not chosen; [`crate::domain::annotation::clamp_confidence`] keeps the value inside
//! `0…1` on construction, so out-of-range input cannot leak into the model.

/// An annotation record: its own id, the transaction it refers to (possibly
/// none), the extracted text, the purchased items, its provenance and its
/// confidence.
#[derive(Debug)]
pub struct Annotation {
    /// The annotation's own content hash (hex, optionally `#N`). Computed by a
    /// later plan item; here it is an opaque string.
    pub id: String,
    /// The transaction id this annotation refers to. EMPTY means the annotation
    /// is orphan/pending and is not linked. A NON-empty ref may equally name a
    /// transaction id that does not exist: the domain has no transaction table
    /// to check against, so both orphan forms are representable and linking is
    /// decided elsewhere.
    pub r#ref: String,
    /// The annotation text as extracted from the mail.
    pub text: String,
    /// Purchased items, one per entry; may be empty. The CSV form joins them
    /// with `|`, escaping a literal `|` as `\|` and a literal `\` as `\\`.
    pub items: Vec<String>,
    /// Provenance: the mbox file and folder the annotation came from.
    pub source: String,
    /// Link confidence, clamped to `0…1`. Low confidence means the link stays
    /// pending for the user to confirm or reject.
    pub confidence: f64,
}

/// Clamp a confidence value into `0…1`, total and never panicking.
///
/// `NaN` maps to `0.0` (a NaN confidence carries no information, so it is the
/// least confident link); anything below `0.0` maps to `0.0`, anything above
/// `1.0` maps to `1.0`, and every other value is returned unchanged.
pub fn clamp_confidence(value: f64) -> f64 {
    if value != value {
        return 0.0;
    }
    if value < 0.0 {
        return 0.0;
    }
    if value > 1.0 {
        return 1.0;
    }
    return value;
}

/// Build an annotation from the annotations.csv column values.
///
/// `items_joined` is the `|`-separated CSV text: an empty string yields an
/// EMPTY item list (not one empty item), a trailing `|` yields no phantom item,
/// and whitespace around each item is trimmed. `confidence` is passed through
/// [`crate::domain::annotation::clamp_confidence`].
///
/// The split happens on UNESCAPED `|` only. Inside `items_joined`, `\` is an
/// escape character: `\|` decodes to a literal `|`, `\\` to a literal `\`; a
/// `\` before any other character decodes as a literal `\` and that character
/// keeps its meaning (so `\x` reads as `\x`, and a lone trailing `\` reads as
/// `\`). No error is ever produced for a malformed escape.
pub fn from_parts(
    id: String,
    ref_id: String,
    text: String,
    items_joined: String,
    source: String,
    confidence: f64,
) -> Annotation {
    let mut items = Vec::<String>::new();
    if items_joined.len() != 0 {
        for item in split_items(&items_joined) {
            let item = item.trim();
            if item.len() != 0 {
                items.push(item.to_string());
            }
        }
    }
    return Annotation {
        id: id,
        r#ref: ref_id,
        text: text,
        items: items,
        source: source,
        confidence: clamp_confidence(confidence),
    };
}

/// Render an item list as the `|`-separated CSV text.
///
/// An empty list renders as an empty string. For the lists this codec produces,
/// [`crate::domain::annotation::from_parts`] splitting the result returns the original
/// list.
///
/// Each item is escaped before joining: every `\` becomes `\\` and every `|`
/// becomes `\|` (the only characters that gain an escape). An item list that
/// contains no `\` and no `|` renders EXACTLY as a plain `"|"` join would —
/// byte for byte — which keeps every existing `annotations.csv` row and every
/// annotation id unchanged (GitHub issue #6).
pub fn items_to_text(items: Vec<String>) -> String {
    let mut text = "".to_string();
    for item in items.iter() {
        if text.len() != 0 {
            text += "|";
        }
        text += &escape_item(item);
    }
    return text;
}

/// Escape one item for the `items` column: `\` first, then `|`.
fn escape_item(item: &str) -> String {
    let mut escaped = String::new();
    for c in item.chars() {
        if c == '\\' || c == '|' {
            escaped.push('\\');
        }
        escaped.push(c);
    }
    return escaped;
}

/// Split the `items` column on unescaped `|` and decode the escapes.
///
/// The segments are returned decoded, untrimmed and unfiltered;
/// [`crate::domain::annotation::from_parts`] does the trimming and drops the empty
/// ones. A `\` before anything other than `|` or `\` stays a literal `\`.
fn split_items(items_joined: &str) -> Vec<String> {
    let mut segments = Vec::<String>::new();
    let mut current = String::new();
    let mut chars = items_joined.chars();
    while let Some(c) = chars.next() {
        if c == '\\' {
            match chars.next() {
                Some('|') => current.push('|'),
                Some('\\') => current.push('\\'),
                Some(other) => {
                    current.push('\\');
                    current.push(other);
                }
                None => current.push('\\'),
            }
        } else if c == '|' {
            segments.push(current);
            current = String::new();
        } else {
            current.push(c);
        }
    }
    segments.push(current);
    return segments;
}

/// The pre-issue-#6 rendering, reproduced for the byte-identity assertion.
#[cfg(test)]
fn plain_join(items: &Vec<String>) -> String {
    let mut text = String::new();
    for item in items.iter() {
        if text.len() != 0 {
            text += "|";
        }
        text += item;
    }
    return text;
}

#[cfg(test)]
fn two_items() -> Vec<String> {
    let mut items = Vec::<String>::new();
    items.push("1x book".to_string());
    items.push("1x ebook".to_string());
    return items;
}

#[cfg(test)]
fn two_trimmed_items() -> Vec<String> {
    let mut items = Vec::<String>::new();
    items.push("a".to_string());
    items.push("b".to_string());
    return items;
}

#[test]
fn confidence_is_clamped_into_range() {
    assert_eq!(clamp_confidence(-0.5), 0.0);
    assert_eq!(clamp_confidence(1.5), 1.0);
    assert_eq!(clamp_confidence(2.0), 1.0);
    assert_eq!(clamp_confidence(0.0 / 0.0), 0.0);
    assert_eq!(clamp_confidence(-(0.0 / 0.0)), 0.0);
    assert_eq!(clamp_confidence(0.0), 0.0);
    assert_eq!(clamp_confidence(1.0), 1.0);
    assert_eq!(clamp_confidence(0.9), 0.9);
}

#[test]
fn confidence_clamping_never_panics() {
    let nasty = [
        0.0 / 0.0,
        -(0.0 / 0.0),
        0.0,
        -0.0,
        1.0,
        -1.0,
        1.0e300,
        -1.0e300,
    ];
    for value in nasty.iter() {
        let clamped = clamp_confidence(*value);
        assert!(clamped >= 0.0);
        assert!(clamped <= 1.0);
    }
}

#[test]
fn annotation_referring_to_unknown_transaction_is_representable() {
    let annotation = from_parts(
        "abc123".to_string(),
        "deadbeef0000".to_string(),
        "PayPal payment to Amazon Services".to_string(),
        "1x book|1x ebook".to_string(),
        "mail_paypal.mbox".to_string(),
        0.9,
    );
    assert_eq!(annotation.r#ref, "deadbeef0000".to_string());
    assert_eq!(annotation.items, two_items());
    assert_eq!(annotation.confidence, 0.9);
}

#[test]
fn annotation_with_empty_ref_is_representable() {
    let annotation = from_parts(
        "abc123".to_string(),
        "".to_string(),
        "PayPal payment to Amazon Services".to_string(),
        "1x book|1x ebook".to_string(),
        "mail_paypal.mbox".to_string(),
        0.9,
    );
    assert_eq!(annotation.r#ref, "".to_string());
}

#[test]
fn empty_items_text_yields_empty_item_list() {
    let annotation = from_parts(
        "abc123".to_string(),
        "deadbeef0000".to_string(),
        "text".to_string(),
        "".to_string(),
        "mail_paypal.mbox".to_string(),
        0.5,
    );
    assert_eq!(annotation.items, Vec::<String>::new());
}

#[test]
fn items_split_on_pipe_and_trimmed() {
    let annotation = from_parts(
        "abc123".to_string(),
        "deadbeef0000".to_string(),
        "text".to_string(),
        "1x book|1x ebook".to_string(),
        "mail_paypal.mbox".to_string(),
        0.5,
    );
    assert_eq!(annotation.items, two_items());
    let trailing = from_parts(
        "abc123".to_string(),
        "".to_string(),
        "text".to_string(),
        "a|".to_string(),
        "mail_paypal.mbox".to_string(),
        0.5,
    );
    assert_eq!(trailing.items.len(), 1);
    assert_eq!(trailing.items[0], "a".to_string());
    let padded = from_parts(
        "abc123".to_string(),
        "".to_string(),
        "text".to_string(),
        " a | b ".to_string(),
        "mail_paypal.mbox".to_string(),
        0.5,
    );
    assert_eq!(padded.items, two_trimmed_items());
}

#[test]
fn items_round_trip_through_text() {
    let text = items_to_text(two_items());
    assert_eq!(text, "1x book|1x ebook".to_string());
    let annotation = from_parts(
        "abc123".to_string(),
        "deadbeef0000".to_string(),
        "t".to_string(),
        text,
        "mail_paypal.mbox".to_string(),
        0.5,
    );
    assert_eq!(annotation.items, two_items());
    assert_eq!(items_to_text(Vec::<String>::new()), "".to_string());
    let empty = from_parts(
        "abc123".to_string(),
        "".to_string(),
        "t".to_string(),
        items_to_text(Vec::<String>::new()),
        "mail_paypal.mbox".to_string(),
        0.5,
    );
    assert_eq!(empty.items, Vec::<String>::new());
}

#[test]
fn fixture_annotation_from_plugin_protocol_survives_construction() {
    let annotation = from_parts(
        "abc123".to_string(),
        "deadbeef0000".to_string(),
        "PayPal payment to Amazon Services".to_string(),
        "1x book|1x ebook".to_string(),
        "mail_paypal.mbox".to_string(),
        0.9,
    );
    assert_eq!(
        annotation.text,
        "PayPal payment to Amazon Services".to_string()
    );
    assert_eq!(annotation.r#ref, "deadbeef0000".to_string());
    assert_eq!(annotation.source, "mail_paypal.mbox".to_string());
    assert_eq!(annotation.items, two_items());
    assert_eq!(annotation.confidence, 0.9);
}

#[test]
fn items_with_a_pipe_survive_the_round_trip() {
    let mut items = Vec::<String>::new();
    items.push("A|B".to_string());
    items.push("C".to_string());
    let text = items_to_text(items.clone());
    // `A|B` becomes `A\|B`, then the separator: `A\|B|C`.
    assert_eq!(text, "A\\|B|C".to_string());
    let annotation = from_parts(
        "abc123".to_string(),
        "deadbeef0000".to_string(),
        "t".to_string(),
        text,
        "mail_x.mbox".to_string(),
        0.5,
    );
    assert_eq!(annotation.items, items);
    // a single item never gains a separator of its own
    assert_eq!(items_to_text(vec!["A|B".to_string()]), "A\\|B".to_string());
    let single = from_parts(
        "abc123".to_string(),
        "".to_string(),
        "t".to_string(),
        items_to_text(vec!["A|B".to_string()]),
        "mail_x.mbox".to_string(),
        0.5,
    );
    assert_eq!(single.items, vec!["A|B".to_string()]);
}

#[test]
fn items_with_a_backslash_survive_the_round_trip() {
    let mut items = Vec::<String>::new();
    items.push("A|B".to_string());
    items.push("C\\D".to_string());
    let text = items_to_text(items.clone());
    assert_eq!(text, "A\\|B|C\\\\D".to_string());
    let annotation = from_parts(
        "abc123".to_string(),
        "deadbeef0000".to_string(),
        "t".to_string(),
        text,
        "mail_x.mbox".to_string(),
        0.5,
    );
    assert_eq!(annotation.items, items);
    // a trailing lone backslash, and a backslash-escaped pipe as the only item
    for tricky in [
        "tail\\".to_string(),
        "\\".to_string(),
        "\\|".to_string(),
        "a\\\\|b".to_string(),
    ] {
        let rendered = items_to_text(vec![tricky.clone()]);
        let back = from_parts(
            "id".to_string(),
            "".to_string(),
            "t".to_string(),
            rendered,
            "mail_x.mbox".to_string(),
            0.5,
        );
        assert_eq!(back.items, vec![tricky]);
    }
}

#[test]
fn a_malformed_escape_decodes_as_a_literal_backslash() {
    // `\x` denotes itself: the backslash survives, `x` keeps its meaning.
    let annotation = from_parts(
        "abc123".to_string(),
        "".to_string(),
        "t".to_string(),
        "a\\xb|c".to_string(),
        "mail_x.mbox".to_string(),
        0.5,
    );
    assert_eq!(annotation.items, vec!["a\\xb".to_string(), "c".to_string()]);
    // a lone backslash followed by nothing survives the split as well
    let lone = from_parts(
        "abc123".to_string(),
        "".to_string(),
        "t".to_string(),
        "x|\\".to_string(),
        "mail_x.mbox".to_string(),
        0.5,
    );
    assert_eq!(lone.items, vec!["x".to_string(), "\\".to_string()]);
}

#[test]
fn escape_free_items_render_byte_identically_to_the_old_join() {
    // every item list that contains no `|` and no `\` renders exactly as it did
    // before the escaping existed (store compatibility: no fixture re-generation)
    let mut fixture_items = Vec::<String>::new();
    fixture_items.push("1x book".to_string());
    fixture_items.push("1x ebook".to_string());
    assert_eq!(
        items_to_text(fixture_items.clone()),
        plain_join(&fixture_items)
    );
    assert_eq!(
        items_to_text(fixture_items.clone()),
        "1x book|1x ebook".to_string()
    );
    let mut with_odd_characters = Vec::<String>::new();
    with_odd_characters.push("2 x REWE; Markt #7".to_string());
    with_odd_characters.push("Gutschein \u{e}ber".to_string());
    with_odd_characters.push("a,b:c&d".to_string());
    assert_eq!(
        items_to_text(with_odd_characters.clone()),
        plain_join(&with_odd_characters)
    );
    assert_eq!(
        items_to_text(Vec::<String>::new()),
        plain_join(&Vec::<String>::new())
    );
    // one item, no separator, exactly as before
    assert_eq!(
        items_to_text(vec!["1x book".to_string()]),
        plain_join(&vec!["1x book".to_string()])
    );
}

#[test]
fn a_mail_subject_with_a_pipe_stays_one_item() {
    // the issue #6 example: a subject containing `|` must not split in two
    let subject = "PayPal | Payment initiated: #111-2222-3333".to_string();
    let text = items_to_text(vec![subject.clone()]);
    assert_eq!(
        text,
        "PayPal \\| Payment initiated: #111-2222-3333".to_string()
    );
    let annotation = from_parts(
        "abc123".to_string(),
        "deadbeef0000".to_string(),
        "PayPal payment to Amazon Services".to_string(),
        text,
        "mail_paypal.mbox".to_string(),
        0.9,
    );
    assert_eq!(annotation.items, vec![subject]);
    // the escaping touches `items` only: `text` and `source` are read back as-is
    assert_eq!(
        annotation.text,
        "PayPal payment to Amazon Services".to_string()
    );
    assert_eq!(annotation.source, "mail_paypal.mbox".to_string());
}

#[test]
fn out_of_range_confidence_clamps_on_construction() {
    let low = from_parts(
        "abc123".to_string(),
        "".to_string(),
        "t".to_string(),
        "".to_string(),
        "mail_paypal.mbox".to_string(),
        -0.5,
    );
    assert_eq!(low.confidence, 0.0);
    let high = from_parts(
        "abc123".to_string(),
        "".to_string(),
        "t".to_string(),
        "".to_string(),
        "mail_paypal.mbox".to_string(),
        1.5,
    );
    assert_eq!(high.confidence, 1.0);
    let nan = from_parts(
        "abc123".to_string(),
        "".to_string(),
        "t".to_string(),
        "".to_string(),
        "mail_paypal.mbox".to_string(),
        0.0 / 0.0,
    );
    assert_eq!(nan.confidence, 0.0);
}
