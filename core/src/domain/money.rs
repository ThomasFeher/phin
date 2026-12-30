//! Money: amounts in the single settlement currency (EUR) as `i64` minor units.
//!
//! An amount is a count of cents, never a floating point number: this module
//! contains no floating point literals or conversions. Parsing accepts the two
//! layouts the fixture bank statements use — layout A writes `1.234,56 €` (dot
//! thousands separator, comma decimal separator) and layout B writes `-1234.56
//! EUR` (dot decimal separator, no thousands separator). The rule that
//! disambiguates a lone dot is documented on [`parse`]; every input that does
//! not fit it yields a typed error rather than a panic.

/// A money value: an integer minor-unit amount together with the record's
/// ISO-4217 currency code. The settlement currency is EUR (see the module
/// doc), but the code is carried per record. This is the domain model behind
/// gate decision D1 (ADR: money-domain-model): `Transaction` will hold it and
/// display sites construct it from wire rows. The type is inert — it neither
/// formats nor parses; [`print`] and [`parse`] remain the canonical
/// conversions. Equality covers both fields: the currency is part of a money
/// value's identity, mirroring the content-hash semantics, under which a USD
/// record hashes differently than its EUR twin.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Money {
    /// The amount in minor units (cents), never a floating point number.
    pub amount: i64,
    /// ISO-4217 code of the currency the amount is counted in (e.g. `EUR`).
    /// Carried per record even though only one settlement currency is
    /// supported; the code is stored as given, without validation.
    pub currency: String,
}

impl Money {
    /// Build a [`Money`] from a minor-unit amount and a currency code; the
    /// code is stored as given (the wire convention is three upper-case
    /// letters, see [`crate::domain::transaction`]).
    pub fn new(amount: i64, currency: &str) -> Self {
        return Money {
            amount: amount,
            currency: currency.to_string(),
        };
    }
}

/// Reason an amount string could not be read as a count of cents.
#[derive(Debug, Eq, PartialEq)]
pub enum ParseError {
    /// Empty, or a character that is not a digit, a separator or a currency
    /// marker; also a thousands grouping that is not groups of three digits.
    Malformed,
    /// The digits do not fit in an `i64` of minor units.
    Overflow,
}

/// Parse an amount string into minor units (cents) of the settlement currency.
///
/// Accepts optional surrounding spaces, an optional leading `-`, an optional
/// trailing `€` or `EUR` marker, dot thousands separators and a comma decimal
/// separator: `"1.234,56 €"` → `123456`, `"-12,00"` → `-1200`, `"0,00"` → `0`,
/// `"1.000"` → `100000`.
///
/// A comma, when present, is always the decimal separator (layout A). Without a
/// comma, dots are thousands separators only when they split the digits into
/// valid groups of three; otherwise the last dot is the decimal separator,
/// which is how layout B's `-1234.56 EUR` is read as `-123456`. `"1.000"`
/// therefore means one thousand euros, not one euro.
pub fn parse(text: &str) -> Result<i64, ParseError> {
    let stripped = strip_currency(text.trim());
    let body = stripped.as_str();
    if body.len() == 0 {
        return Err(ParseError::Malformed);
    }
    let negative = body.starts_with("-");
    let digits_part = if negative { &body[1..] } else { body };
    if digits_part.len() == 0 {
        return Err(ParseError::Malformed);
    }

    let comma_at = digits_part.rfind(',');
    let dot_at = digits_part.rfind('.');
    let split_at = match comma_at {
        Some(at) => Some(at),
        None => match dot_at {
            Some(at) => {
                if groups_are_valid(digits_part) {
                    None
                } else {
                    Some(at)
                }
            }
            None => None,
        },
    };

    let whole: &str;
    let frac: &str;
    match split_at {
        None => {
            whole = digits_part;
            frac = "";
        }
        Some(at) => {
            whole = &digits_part[..at];
            frac = &digits_part[(at + 1)..];
        }
    }

    if !all_digits(whole, true) || !all_digits(frac, false) || frac.len() > 2 {
        return Err(ParseError::Malformed);
    }
    if !groups_are_valid(whole) {
        return Err(ParseError::Malformed);
    }

    let units = to_minor(whole, frac);
    match units {
        None => {
            return Err(ParseError::Overflow);
        }
        Some(value) => {
            if negative {
                match value.checked_neg() {
                    None => {
                        return Err(ParseError::Overflow);
                    }
                    Some(negated) => {
                        return Ok(negated);
                    }
                }
            }
            return Ok(value);
        }
    }
}

/// Render minor units into the canonical value-only numeric form, e.g.
/// `-123456` → `"-1.234,56"` — no currency marker; [`print_with_currency`]
/// appends the unit for display. Printing then parsing is the identity: the
/// value-only output is marker-less layout A, which [`parse`] accepts (the
/// `parses_layout_a_vectors` golden), so the production round-trip
/// (parsers → `from_parts` → `parse`) is unaffected.
pub fn print(amount: i64) -> String {
    return value_text(amount);
}

/// Render minor units as value plus an explicit currency unit: the settlement
/// currency (`"EUR"`, or an empty code) renders the ` €` form
/// (`"-1.234,56 €"`), any other code renders as given (`"12,34 USD"`).
/// Currency-aware display form; DISPLAY-ONLY — [`parse`] does not read this
/// output; the value-only [`print`] output remains parseable (marker-less
/// layout A, the `parses_layout_a_vectors` golden), keeping the production
/// round-trip invariant (the `from_parts` INVARIANT of
/// [`crate::domain::transaction`]) intact.
pub fn print_with_currency(amount: i64, currency: &str) -> String {
    if currency == "EUR" || currency.len() == 0 {
        return format!("{} €", print(amount));
    }
    return format!("{} {}", print(amount), currency);
}

/// The canonical value-only digits `{sign}{grouped},{cents}` — the ONE source
/// of the numeric form, used by [`print`] and through it by
/// [`print_with_currency`], so the two layouts cannot drift. `i64::MIN` goes
/// through the same `wrapping_sub` magnitude path as every amount: no panic.
fn value_text(amount: i64) -> String {
    let negative = amount < 0;
    let magnitude = if negative {
        0u64.wrapping_sub(amount as u64)
    } else {
        amount as u64
    };
    let whole = magnitude / 100;
    let cents = magnitude % 100;
    let grouped = group_thousands(whole);
    let cents_text = format!("{cents:02}");
    let sign = if negative { "-" } else { "" };
    return format!("{sign}{grouped},{cents_text}");
}

/// Drop the optional trailing `€` or `EUR` marker and the space around it.
fn strip_currency(text: &str) -> String {
    let body = text.trim();
    if body.ends_with("€") {
        return body[..body.len() - "€".len()].trim().to_string();
    }
    if body.ends_with("EUR") {
        return body[..body.len() - "EUR".len()].trim().to_string();
    }
    return body.to_string();
}

/// True when every character is an ASCII digit, dots being allowed only when
/// `allow_dots` is set (empty strings are vacuously true).
fn all_digits(text: &str, allow_dots: bool) -> bool {
    for byte in text.bytes() {
        if is_digit(byte) {
            continue;
        }
        if allow_dots && byte == b'.' {
            continue;
        }
        return false;
    }
    return true;
}

/// True when one byte is an ASCII digit.
fn is_digit(byte: u8) -> bool {
    return byte >= b'0' && byte <= b'9';
}

/// Validate the dot thousands grouping: a leading group of one to three digits
/// followed by groups of exactly three digits. Dot-free digits are valid.
fn groups_are_valid(text: &str) -> bool {
    if text.len() == 0 || !all_digits(text, true) {
        return false;
    }
    if !text.contains('.') {
        return true;
    }
    let mut group_size = 0;
    let mut dots_seen = 0;
    for byte in text.bytes() {
        if byte != b'.' {
            group_size = group_size + 1;
            continue;
        }
        dots_seen = dots_seen + 1;
        if group_size < 1 || group_size > 3 {
            return false;
        }
        group_size = 0;
    }
    if dots_seen > 0 && group_size != 3 {
        return false;
    }
    return group_size >= 1 && group_size <= 3;
}

/// Combine the euro digits and the (at most two) decimal digits into minor
/// units, or `None` when the value does not fit an `i64`.
fn to_minor(whole: &str, frac: &str) -> Option<i64> {
    let plain = whole.replace(".", "").to_string();
    if plain.len() == 0 {
        return None;
    }
    let mut combined = plain + frac;
    if frac.len() == 0 {
        combined = combined + "00";
    }
    if frac.len() == 1 {
        combined.push('0');
    }

    let mut value = 0i64;
    for byte in combined.bytes() {
        let digit = (byte - b'0') as i64;
        let shifted = match value.checked_mul(10) {
            None => {
                return None;
            }
            Some(moved) => moved.checked_add(digit),
        };
        match shifted {
            None => {
                return None;
            }
            Some(total) => {
                value = total;
            }
        }
    }
    return Some(value);
}

/// Insert dot thousands separators into a non-negative integer.
fn group_thousands(whole: u64) -> String {
    let digits = whole.to_string();
    let mut shown = Vec::<String>::new();
    let head = digits.len() % 3;
    let mut index = 0;
    if head > 0 {
        shown.push(digits[..head].to_string());
        index = head;
    }
    while index < digits.len() {
        if index > 0 {
            shown.push(".".to_string());
        }
        shown.push(digits[index..index + 3].to_string());
        index = index + 3;
    }
    return shown.join("");
}

#[test]
fn parses_layout_a_vectors() {
    assert!(parse("1.234,56 €").unwrap() == 123456);
    assert!(parse("-12,00").unwrap() == -1200);
    assert!(parse("0,00").unwrap() == 0);
    assert!(parse("1.000").unwrap() == 100000);
}

#[test]
fn parses_layout_b_vector() {
    assert!(parse("-1234.56 EUR").unwrap() == -123456);
    assert!(parse("1234.56 EUR").unwrap() == 123456);
}

#[test]
fn garbage_yields_typed_error() {
    assert!(parse("12,34 €x").is_err());
    assert!(parse("").is_err());
    assert!(parse("-").is_err());
    assert!(parse("1,2,3").is_err());
    assert!(parse("1.2345").is_err());
    assert!(parse("1,234").is_err());
    assert!(parse("12 34").is_err());
}

#[test]
fn overflow_is_typed() {
    assert!(parse("92233720368547758.08").is_err());
    assert!(parse("92233720368547758.07").unwrap() == 9223372036854775807);
}

#[test]
fn print_round_trip_is_identity() {
    for amount in [-123456, 0, 123456, 100, -5] {
        let text = print(amount);
        assert!(parse(&text).unwrap() == amount);
    }
    for text in ["-1.234,56", "0,00", "1.234,56", "1,00", "-0,05"] {
        assert!(print(parse(&text).unwrap()) == text);
    }
}

#[test]
fn sign_and_grouping_are_rendered() {
    assert!(print(-123456) == "-1.234,56");
    assert!(print(123456) == "1.234,56");
    assert!(print(100000000) == "1.000.000,00");
    assert!(print(5) == "0,05");
    assert!(print(0) == "0,00");
}

#[test]
fn print_with_currency_renders_the_default_unit() {
    assert!(print_with_currency(-123456, "EUR") == "-1.234,56 €");
    assert!(print_with_currency(-123456, "") == "-1.234,56 €");
    assert!(print_with_currency(0, "EUR") == "0,00 €");
    assert!(print_with_currency(0, "") == "0,00 €");
}

#[test]
fn print_with_currency_renders_other_codes_as_given() {
    assert!(print_with_currency(1234, "USD") == "12,34 USD");
    assert!(print_with_currency(-123456, "USD") == "-1.234,56 USD");
    assert!(print_with_currency(-800, "USD") == "-8,00 USD");
    assert!(print_with_currency(96051, "GBP") == "960,51 GBP");
    // Display-only, no validation (D2): an odd code renders as given.
    assert!(print_with_currency(1234, "usd") == "12,34 usd");
}

#[test]
fn print_with_currency_covers_i64_min_without_panic() {
    // i64::MIN's magnitude (2^63 minor units) goes through the same
    // wrapping_sub path: hand-computed, and no panic.
    assert!(print(i64::MIN) == "-92.233.720.368.547.758,08");
    assert!(print_with_currency(i64::MIN, "USD") == "-92.233.720.368.547.758,08 USD");
}

#[test]
fn money_holds_amount_and_currency() {
    let eur = Money::new(-123456, "EUR");
    assert_eq!(eur.amount, -123456);
    assert_eq!(eur.currency, "EUR");
    let usd = Money::new(250, "USD");
    assert_eq!(usd.amount, 250);
    assert_eq!(usd.currency, "USD");
}

#[test]
fn money_equality_covers_currency() {
    assert_ne!(Money::new(-123456, "EUR"), Money::new(-123456, "USD"));
    assert_eq!(Money::new(1234, "USD"), Money::new(1234, "USD"));
}
