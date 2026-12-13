// ============================================================================
// T30 — THE CROSS-RENDERER PARITY TEST FOR THE CONFIG REFUSAL.
//
// One `transport_cfg::ConfigIssue` is rendered FOUR times, by four private
// functions in four different files:
//
//   * `config_refusal_text` in `core/src/main.rs` — the daemon's stderr,
//   * `config_issue_text` in `core/src/protocol/import_work.rs` — the import stream,
//   * `config_issue_text` in `core/src/protocol/analysis_work.rs` — the analysis stream,
//   * `config_issue_text` in `cli/src/session.rs` — the interface's own stderr.
//
// Each of those four files pins ITS OWN sentences, and each pin proves only its
// own file. Four pins therefore do not prove the four AGREE: if one renderer's
// wording drifts, its own pin travels with the drift and stays green while the
// three unchanged renderers keep the old wording. That gap is what this suite
// closes: ONE test that reads the four SOURCE FILES, pulls the `format!` sentence
// each renderer holds for each `ConfigIssue` variant — WITH the arguments that
// fill that sentence in — and fails on any mismatch.
//
// WHY A SOURCE SCAN AND NOT A CALL: all four renderers are private functions of
// their modules, and `main.rs` belongs to the `core` BINARY, which an
// integration test can never call at all. The only way to compare the four is
// through their text, so this suite scans text. It adds NO visibility, renames
// NOTHING, and moves NOTHING: the renderers are untouched.
//
// WHY KEYING OFF `format!` AND NOT OFF A HARDCODED EXPECTED SENTENCE LIST: a list
// of expected sentences in this file would compare the four renderers against a
// FIFTH copy of themselves — four agreeing renderers plus a stale list here
// would fail loudly, but so would a rename that changes all five together, and a
// renderer that lost its sentence entirely could be hidden by the list. Instead
// the assertion is RELATIONAL: the sentence of renderer N is what renderer N's
// `format!` literal says, and the only expectation this file holds is the set of
// VARIANTS, which it reads out of the `ConfigIssue` enum itself, so the suite
// cannot pass vacuously and cannot miss a new variant.
//
// THE VACUITY GUARDS, each of which FAILS LOUDLY rather than skipping:
//
//   1. each renderer function must be found, and found EXACTLY ONCE, in its file;
//   2. every arm of every renderer must carry exactly one `format!` with exactly
//      one string literal — so a sentence built any other way (concatenation, a
//      `to_string` of a constant, a nested `format!`) stops the suite rather
//      than being read as an empty sentence;
//   3. the set of variants a renderer handles must EQUAL the variant set of the
//      `ConfigIssue` enum — a renderer that loses an arm, and a variant no
//      renderer renders, both fail here;
//   4. no duplicate arm in any renderer, and no duplicate variant in the enum;
//   5. every sentence non-empty and sentence-shaped (it carries a space);
//   6. the number of sentences compared is `4 x variants`, and `variants` is
//      non-empty — a scan that finds nothing compares nothing, and comparing
//      nothing is what this suite must never do;
//   7. every arm's `format!` ARGUMENTS, normalised to `placeholder -> the
//      expression it is fed`, must agree across the four renderers too — a
//      sentence whose argument drifts is a different text shown to the user.
//
// A COMMENT CANNOT MAKE THIS PASS: comments are removed by the scanner before
// anything is matched, and no assertion reads a comment. Editing prose in a
// renderer changes nothing here; editing a renderer's `format!` literal is the
// only way to move its sentence.
//
// WHAT THIS SUITE DOES NOT PROVE: that a renderer is ever CALLED, and that a
// sentence is ever seen by a user — the per-renderer pins and the lifecycle
// suites own that. What it COMPARES BESIDES THE SENTENCE: the expression each
// placeholder of that sentence is fed, because an arm can keep its sentence and
// change what the user sees anyway — `text = text` becoming
// `text = text.to_uppercase()` renders DIFFERENT TEXT for the same issue. An
// implicit inline capture (a `{text}` with no argument) normalises to the
// variable of the same name, which is what an inline capture feeds, so the three
// renderers using inline captures and the one spelling `text = text` agree.
// ============================================================================

use std::collections::BTreeMap;
use std::path::PathBuf;

/// The four renderers as `(repo-relative file, function name)`, in the order the
/// table above spells them. A fifth renderer means adding a row here.
const RENDERERS: [(&str, &str); 4] = [
    ("core/src/main.rs", "config_refusal_text"),
    ("core/src/protocol/import_work.rs", "config_issue_text"),
    ("core/src/protocol/analysis_work.rs", "config_issue_text"),
    ("cli/src/session.rs", "config_issue_text"),
];

/// Where the COMPLETE list of `ConfigIssue` variants comes from: the enum
/// itself, not a list kept here.
const ENUM_SOURCE: &str = "core/src/technical/transport_cfg.rs";

/// The enum whose variants every renderer must handle.
const ENUM_NAME: &str = "ConfigIssue";

/// The path prefix every renderer arm is spelled with inside a match.
const ISSUE_PATH: &str = "transport_cfg::ConfigIssue::";

#[test]
fn the_four_config_renderers_agree_word_for_word() {
    // The complete set of variants, read out of the enum: the SAME list every
    // renderer is held to, so a new variant of the enum is a new row of this
    // table without this file changing.
    let variants = enum_variants(ENUM_SOURCE, ENUM_NAME);
    if variants.is_empty() {
        panic!(
            "no variants of `pub enum {ENUM_NAME}` were found in {ENUM_SOURCE}; \
             the parity test would compare nothing and pass vacuously"
        );
    }

    // Every renderer's map of variant -> arm (its sentence and its arguments).
    let mut readings: Vec<(&str, BTreeMap<String, Arm>)> = Vec::new();
    for (file, function) in RENDERERS {
        let arms = renderer_arms(file, function, &variants);
        readings.push((file, arms));
    }

    // The table: variant x renderer, one row per variant of the enum. BOTH the
    // sentence and the arguments that fill it in must be the same everywhere.
    let mut failures: Vec<String> = Vec::new();
    let mut compared = 0usize;
    for variant in variants.iter() {
        let mut shown: Vec<(&str, &Arm)> = Vec::new();
        for (file, arms) in readings.iter() {
            match arms.get(variant) {
                None => {}
                Some(arm) => {
                    compared += 1;
                    shown.push((file, arm));
                }
            }
        }
        if shown.len() != RENDERERS.len() {
            failures.push(format!(
                "`ConfigIssue::{variant}` reached {}/{} renderers, not all {}",
                shown.len(),
                RENDERERS.len(),
                RENDERERS.len()
            ));
            continue;
        }
        let first = shown[0].1;
        for index in 1..shown.len() {
            if shown[index].1.sentence != first.sentence
                || shown[index].1.arguments != first.arguments
            {
                let mut report = format!(
                    "`ConfigIssue::{variant}` does NOT render word-for-word across the four renderers:"
                );
                for (file, arm) in shown.iter() {
                    report.push_str(&format!("\n  {file}: {}", arm.describe()));
                }
                failures.push(report);
                break;
            }
        }
    }

    if compared != variants.len() * RENDERERS.len() {
        failures.push(format!(
            "compared {compared} sentences, expected {} ({} variants x {} renderers)",
            variants.len() * RENDERERS.len(),
            variants.len(),
            RENDERERS.len()
        ));
    }

    if !failures.is_empty() {
        panic!(
            "the four renderers of `transport_cfg::ConfigIssue` must agree word-for-word:\n{}",
            failures.join("\n")
        );
    }
}

// ----------------------------------------------------------------------------
// The scanner: text -> the sentences the text renders
// ----------------------------------------------------------------------------

/// The code of `file` with every comment REMOVED and every string, char and raw
/// string kept exactly as written. Comments are what would otherwise let an edit
/// of prose move an assertion, so they are gone before anything is matched.
fn code_only(text: &str) -> Vec<char> {
    let input: Vec<char> = text.chars().collect();
    let mut out: Vec<char> = Vec::new();
    let mut i = 0usize;
    let n = input.len();
    while i < n {
        if input[i] == '/' && i + 1 < n && input[i + 1] == '/' {
            while i < n && input[i] != '\n' {
                i += 1;
            }
            continue;
        }
        if input[i] == '/' && i + 1 < n && input[i + 1] == '*' {
            let mut depth = 1usize;
            i += 2;
            while i < n && depth > 0 {
                if input[i] == '/' && i + 1 < n && input[i + 1] == '*' {
                    depth += 1;
                    i += 2;
                } else if input[i] == '*' && i + 1 < n && input[i + 1] == '/' {
                    depth -= 1;
                    i += 2;
                } else {
                    i += 1;
                }
            }
            out.push(' ');
            continue;
        }
        match literal_span(&input, i) {
            None => {
                out.push(input[i]);
                i += 1;
            }
            Some(end) => {
                while i <= end {
                    out.push(input[i]);
                    i += 1;
                }
            }
        }
    }
    out
}

/// If `code[start]` starts a string, char or raw string literal, the index of
/// its LAST character; `None` otherwise. Used to keep the scanners of this suite
/// out of the text inside literals and out of lifetimes.
fn literal_span(code: &[char], start: usize) -> Option<usize> {
    let n = code.len();
    if start >= n {
        return None;
    }
    if code[start] == '"' {
        let mut i = start + 1;
        while i < n {
            if code[i] == '\\' {
                i += 2;
                continue;
            }
            if code[i] == '"' {
                return Some(i);
            }
            i += 1;
        }
        return None;
    }
    if code[start] == 'r' {
        let mut j = start + 1;
        let mut hashes = 0usize;
        while j < n && code[j] == '#' {
            hashes += 1;
            j += 1;
        }
        if j < n && code[j] == '"' {
            let mut i = j + 1;
            while i < n {
                if code[i] == '"' {
                    let closing = "\"".to_string() + &"#".repeat(hashes);
                    let head: String = code[i..].iter().take(hashes + 1).collect();
                    if head == closing {
                        return Some(i + hashes);
                    }
                }
                i += 1;
            }
        }
        return None;
    }
    if code[start] == '\'' {
        // A CHAR LITERAL is `'x'`, `'\x'` (which covers `'\''`, `'\\'` and
        // `'\n'`) or a unicode escape `'\u{...}'`; anything that starts with a
        // quote and does not read like one is a LIFETIME, which is NOT a
        // literal and must not swallow the text after it. The unicode form is
        // handled because its `}` would otherwise be counted as a brace by
        // `first_brace` and `closing_brace` and would mis-slice a scanned body.
        let two = if n > start + 1 {
            code[start + 1]
        } else {
            '\u{0}'
        };
        let three = if n > start + 2 {
            code[start + 2]
        } else {
            '\u{0}'
        };
        if two != '\'' && two != '\\' && three == '\'' {
            return Some(start + 2);
        }
        if two == '\\' && three == 'u' {
            // `'\u{XXXX}'`: the literal ends at the `'` that closes the braces.
            let mut close = start + 3;
            while close < n && code[close] != '}' {
                close += 1;
            }
            if close + 1 < n && code[close] == '}' && code[close + 1] == '\'' {
                return Some(close + 1);
            }
        }
        if two == '\\' && n > start + 3 && code[start + 3] == '\'' {
            return Some(start + 3);
        }
        return None;
    }
    None
}

/// Every index at which `needle` occurs in `code`, outside any literal.
fn find_needle(code: &[char], needle: &str) -> Vec<usize> {
    let want: Vec<char> = needle.chars().collect();
    let mut found: Vec<usize> = Vec::new();
    let n = code.len();
    let mut i = 0usize;
    while i < n {
        match literal_span(code, i) {
            None => {
                if i + want.len() <= n && code[i..i + want.len()] == want[..] {
                    found.push(i);
                    i += want.len();
                    continue;
                }
                i += 1;
            }
            Some(end) => {
                i = end + 1;
            }
        }
    }
    found
}

/// The index of the first `{` at or after `start` that is not inside a literal.
fn first_brace(code: &[char], start: usize) -> Option<usize> {
    let n = code.len();
    let mut i = start;
    while i < n {
        match literal_span(code, i) {
            None => {
                if code[i] == '{' {
                    return Some(i);
                }
                i += 1;
            }
            Some(end) => {
                i = end + 1;
            }
        }
    }
    None
}

/// The index of the `}` that closes the `{` at `open`, literals skipped.
fn closing_brace(code: &[char], open: usize) -> Option<usize> {
    let n = code.len();
    let mut depth = 0usize;
    let mut i = open;
    while i < n {
        match literal_span(code, i) {
            None => {
                if code[i] == '{' {
                    depth += 1;
                }
                if code[i] == '}' {
                    depth -= 1;
                    if depth == 0 {
                        return Some(i);
                    }
                }
                i += 1;
            }
            Some(end) => {
                i = end + 1;
            }
        }
    }
    None
}

/// The code of `file` that lies in the body of `fn function(..) { .. }`.
fn function_body(file: &str, function: &str) -> Vec<char> {
    let code = code_only(&read_file(file));
    let signature = format!("fn {function}(");
    let at = find_needle(&code, &signature);
    if at.len() != 1 {
        panic!(
            "expected exactly one `fn {function}(` in {file}, found {}; the parity \
             scanner cannot tell which renderer to read",
            at.len()
        );
    }
    let open = match first_brace(&code, at[0] + signature.len()) {
        None => {
            panic!("`fn {function}(` in {file} has no body; nothing to read");
        }
        Some(index) => index,
    };
    let close = match closing_brace(&code, open) {
        None => {
            panic!("the body of `fn {function}(` in {file} is not closed");
        }
        Some(index) => index,
    };
    code[open + 1..close].to_vec()
}

/// One arm of one renderer: the format string it fills in, AND the expression
/// each placeholder of that string is fed. Both halves are compared across the
/// four renderers, because a sentence that agrees while its arguments differ
/// still shows the user different text for the same issue.
struct Arm {
    sentence: String,
    arguments: BTreeMap<String, String>,
}

impl Arm {
    /// How one arm renders itself in a failure message: the sentence, and the
    /// `placeholder = expression` pairs that fill it in.
    fn describe(&self) -> String {
        let mut filled: Vec<String> = Vec::new();
        for name in self.arguments.keys() {
            match self.arguments.get(name) {
                None => {}
                Some(expression) => {
                    filled.push(format!("{name} = {expression}"));
                }
            }
        }
        format!("{} [arguments: {}]", self.sentence, filled.join(", "))
    }
}

/// The arm each variant of `ConfigIssue` gets in `fn function(..)` of `file`,
/// keyed by the variant the arm matches. Keyed to `variants`, the complete set:
/// every variant must be handled exactly once, and nothing else may be handled.
fn renderer_arms(file: &str, function: &str, variants: &[String]) -> BTreeMap<String, Arm> {
    let body = function_body(file, function);
    let arms = find_needle(&body, ISSUE_PATH);
    if arms.is_empty() {
        panic!(
            "`{function}` of {file} matches no `transport_cfg::ConfigIssue` arm at all; \
             it renders nothing, which is a parity failure, not an empty test"
        );
    }
    let mut held: BTreeMap<String, Arm> = BTreeMap::new();
    for position in 0..arms.len() {
        let start = arms[position];
        let name_at = start + ISSUE_PATH.len();
        let mut end = name_at;
        let n = body.len();
        while end < n && (body[end].is_alphanumeric() || body[end] == '_') {
            end += 1;
        }
        let variant: String = body[name_at..end].iter().collect();
        if variant.is_empty() {
            panic!("`{function}` of {file} has an arm naming no variant at all");
        }
        // The arm BODY is everything up to the next arm (or the end of the body).
        let arm_end = if position + 1 < arms.len() {
            arms[position + 1]
        } else {
            n
        };
        let arm: Vec<char> = body[start..arm_end].to_vec();
        let rendered = arm_of_renderer(file, function, &variant, &arm);
        match held.insert(variant.to_string(), rendered) {
            None => {}
            Some(_) => {
                panic!(
                    "`{function}` of {file} handles `ConfigIssue::{variant}` twice; \
                     parity needs one sentence per variant"
                );
            }
        }
    }

    // Guard 3: the renderer handles EXACTLY the variants of the enum. A lost arm
    // and a variant that reached no renderer both stop the run here.
    for variant in variants.iter() {
        if !held.contains_key(variant) {
            panic!(
                "`{function}` of {file} does not handle `ConfigIssue::{variant}` at all; \
                 the enum carries it and the user must be shown a sentence for it"
            );
        }
    }
    for name in held.keys() {
        if !variants.iter().any(|known| known == name) {
            panic!(
                "`{function}` of {file} handles `ConfigIssue::{name}`, which the enum of \
                 {ENUM_SOURCE} does not carry"
            );
        }
    }
    held
}

/// What one arm renders: its format string and the arguments that fill it in.
/// The arm must carry `=>`, exactly one `format!`, and exactly one string
/// literal right after that `format!(`.
fn arm_of_renderer(file: &str, function: &str, variant: &str, arm: &[char]) -> Arm {
    if find_needle(arm, "=>").is_empty() {
        panic!("the `ConfigIssue::{variant}` arm of `{function}` of {file} has no `=>`");
    }
    let formats = find_needle(arm, "format!");
    if formats.len() != 1 {
        panic!(
            "the `ConfigIssue::{variant}` arm of `{function}` of {file} holds {} `format!` \
             calls, exactly one is required; a sentence built by concatenation, a \
             constant, or no call at all is a parity failure",
            formats.len()
        );
    }
    let open = formats[0] + "format!".len();
    // Past the `format!` comes its `(`, then whitespace, then the format string.
    let mut i = open;
    while i < arm.len() && arm[i].is_whitespace() {
        i += 1;
    }
    let mut call_open = i;
    if i < arm.len() && arm[i] == '(' {
        call_open = i;
        i += 1;
    }
    if call_open >= arm.len() || arm[call_open] != '(' {
        panic!(
            "the `format!` of the `ConfigIssue::{variant}` arm of `{function}` of {file} is \
             not a call on its format string"
        );
    }
    while i < arm.len() && arm[i].is_whitespace() {
        i += 1;
    }
    let (sentence, after) = match read_literal(arm, i) {
        None => {
            panic!(
                "the `format!` of the `ConfigIssue::{variant}` arm of `{function}` of {file} \
                 takes no string literal; its sentence is unreadable by this suite"
            );
        }
        Some(pair) => pair,
    };
    if sentence.is_empty() {
        panic!(
            "the `ConfigIssue::{variant}` arm of `{function}` of {file} renders an empty \
             sentence; the user would be shown nothing"
        );
    }
    if !sentence.chars().any(|held| held == ' ') {
        panic!(
            "the sentence of the `ConfigIssue::{variant}` arm of `{function}` of {file} is \
            [{sentence}]; a rendered sentence is a sentence, not a word"
        );
    }
    let arguments = format_arguments(file, function, variant, arm, call_open, after, &sentence);
    Arm {
        sentence,
        arguments,
    }
}

/// The arguments of the arm's `format!` call, normalised to
/// `placeholder -> the expression that placeholder is fed`:
///
/// * an explicit NAMED argument (`text = text`) carries its own name and
///   expression, with whitespace collapsed so that a reformat is not a mismatch;
/// * an INLINE capture (a `{text}` with no argument) normalises to the variable
///   of the same name, which is exactly what an inline capture feeds, so an
///   implicit renderer and a `name = name` renderer agree;
/// * a POSITIONAL hole (`{}`) is recorded under its position `[0]`, `[1]`, and
///   the count of holes and arguments must match or the suite stops loudly.
fn format_arguments(
    file: &str,
    function: &str,
    variant: &str,
    arm: &[char],
    call_open: usize,
    after: usize,
    sentence: &str,
) -> BTreeMap<String, String> {
    let close = match closing_paren(arm, call_open) {
        None => {
            panic!(
                "the `format!` of the `ConfigIssue::{variant}` arm of `{function}` of {file} \
                 is not closed"
            );
        }
        Some(index) => index,
    };
    let tail: Vec<char> = arm[after..close].to_vec();
    let (inlines, holes) = placeholders_of(sentence);
    let mut arguments: BTreeMap<String, String> = BTreeMap::new();
    let mut positional: Vec<String> = Vec::new();
    // The format string is NOT an argument; the tail of the call is every
    // argument that follows it, split at the top-level commas of the call.
    let mut segments = top_level_split(&tail, ',');
    if !segments.is_empty() {
        segments.remove(0);
    }
    for segment in segments.iter() {
        let trimmed = normalise(segment);
        if trimmed.is_empty() {
            continue;
        }
        match named_argument(segment) {
            None => {
                positional.push(trimmed);
            }
            Some((name, expression)) => {
                if !inlines.iter().any(|held| held == &name) {
                    panic!(
                        "the `format!` of the `ConfigIssue::{variant}` arm of `{function}` of \
                         {file} passes [{name}], which its format string never uses"
                    );
                }
                match arguments.insert(name, expression) {
                    None => {}
                    Some(_) => {
                        panic!(
                            "the `format!` of the `ConfigIssue::{variant}` arm of `{function}` \
                             of {file} passes the same placeholder twice"
                        );
                    }
                }
            }
        }
    }
    if positional.len() != holes {
        panic!(
            "the `format!` of the `ConfigIssue::{variant}` arm of `{function}` of {file} has \
             {holes} positional placeholder(s) and {} positional argument(s)",
            positional.len()
        );
    }
    for index in 0..positional.len() {
        arguments.insert(format!("[{index}]"), positional[index].to_string());
    }
    for name in inlines.iter() {
        if !arguments.contains_key(name) {
            // The inline capture of the variable that carries the name.
            arguments.insert(name.to_string(), name.to_string());
        }
    }
    arguments
}

/// The placeholder names (`{text}`, `{text:?}`) and the count of positional
/// holes (`{}`) of a format string. A doubled brace is an escaped brace.
fn placeholders_of(sentence: &str) -> (Vec<String>, usize) {
    let chars: Vec<char> = sentence.chars().collect();
    let mut names: Vec<String> = Vec::new();
    let mut holes = 0usize;
    let mut i = 0usize;
    while i < chars.len() {
        if chars[i] == '{' {
            if i + 1 < chars.len() && chars[i + 1] == '{' {
                i += 2;
                continue;
            }
            let mut j = i + 1;
            let mut name = String::new();
            while j < chars.len() && (chars[j].is_alphanumeric() || chars[j] == '_') {
                name.push(chars[j]);
                j += 1;
            }
            if name.is_empty() {
                if j < chars.len() && chars[j] == '}' {
                    holes += 1;
                    i = j + 1;
                    continue;
                }
                i += 1;
                continue;
            }
            names.push(name);
            i = j;
            continue;
        }
        if chars[i] == '}' && i + 1 < chars.len() && chars[i + 1] == '}' {
            i += 2;
            continue;
        }
        i += 1;
    }
    (names, holes)
}

/// The `name` and the NORMALISED expression of a `name = expression` argument,
/// or `None` when the segment is a positional argument.
fn named_argument(segment: &[char]) -> Option<(String, String)> {
    let mut i = 0usize;
    while i < segment.len() && segment[i].is_whitespace() {
        i += 1;
    }
    let mut end = i;
    while end < segment.len() && (segment[end].is_alphanumeric() || segment[end] == '_') {
        end += 1;
    }
    if end == i {
        return None;
    }
    let name: String = segment[i..end].iter().collect();
    let mut j = end;
    while j < segment.len() && segment[j].is_whitespace() {
        j += 1;
    }
    if j >= segment.len() || segment[j] != '=' {
        return None;
    }
    if j + 1 < segment.len() && segment[j + 1] == '=' {
        return None;
    }
    Some((name, normalise(&segment[j + 1..])))
}

/// `segment` as one line of text: leading and trailing whitespace gone, every
/// run of whitespace inside it a single space, so a reformat of an expression is
/// not read as a change of expression.
fn normalise(segment: &[char]) -> String {
    let mut out = String::new();
    for c in segment.iter() {
        if c.is_whitespace() {
            if !out.is_empty() && !out.ends_with(' ') {
                out.push(' ');
            }
            continue;
        }
        out.push(*c);
    }
    while out.ends_with(' ') {
        out.pop();
    }
    out
}

/// The segments of `code` split at every top-level `separator`, delimiters and
/// literals balanced.
fn top_level_split(code: &[char], separator: char) -> Vec<Vec<char>> {
    let mut segments: Vec<Vec<char>> = Vec::new();
    let mut current: Vec<char> = Vec::new();
    let mut depth = 0usize;
    let mut i = 0usize;
    while i < code.len() {
        match literal_span(code, i) {
            None => {
                let c = code[i];
                if c == '(' || c == '[' || c == '{' {
                    depth += 1;
                }
                if c == ')' || c == ']' || c == '}' {
                    if depth > 0 {
                        depth -= 1;
                    }
                }
                if c == separator && depth == 0 {
                    segments.push(current.to_vec());
                    current = Vec::new();
                } else {
                    current.push(c);
                }
                i += 1;
            }
            Some(end) => {
                while i <= end {
                    current.push(code[i]);
                    i += 1;
                }
            }
        }
    }
    segments.push(current);
    segments
}

/// The index of the `)` that closes the `(` at `open`, literals skipped.
fn closing_paren(code: &[char], open: usize) -> Option<usize> {
    let n = code.len();
    let mut depth = 0usize;
    let mut i = open;
    while i < n {
        match literal_span(code, i) {
            None => {
                if code[i] == '(' {
                    depth += 1;
                }
                if code[i] == ')' {
                    if depth == 0 {
                        return None;
                    }
                    depth -= 1;
                    if depth == 0 {
                        return Some(i);
                    }
                }
                i += 1;
            }
            Some(end) => {
                i = end + 1;
            }
        }
    }
    None
}

/// The text inside the string literal that starts at `start`, and the index just
/// past it. Escape sequences are kept as written, since this suite compares the
/// FORMAT STRING, placeholders included.
fn read_literal(code: &[char], start: usize) -> Option<(String, usize)> {
    let n = code.len();
    if start >= n {
        return None;
    }
    if code[start] == '"' {
        let mut out = String::new();
        let mut i = start + 1;
        while i < n {
            if code[i] == '\\' && i + 1 < n {
                out.push(code[i]);
                out.push(code[i + 1]);
                i += 2;
                continue;
            }
            if code[i] == '"' {
                return Some((out, i + 1));
            }
            out.push(code[i]);
            i += 1;
        }
        return None;
    }
    if code[start] == 'r' {
        let mut j = start + 1;
        let mut hashes = 0usize;
        while j < n && code[j] == '#' {
            hashes += 1;
            j += 1;
        }
        if j < n && code[j] == '"' {
            let closing = "\"".to_string() + &"#".repeat(hashes);
            let mut out = String::new();
            let mut i = j + 1;
            while i < n {
                if code[i] == '"' {
                    let head: String = code[i..].iter().take(hashes + 1).collect();
                    if head == closing {
                        return Some((out, i + hashes + 1));
                    }
                }
                out.push(code[i]);
                i += 1;
            }
        }
    }
    None
}

/// The variant names of `pub enum <name> { .. }` inside `file`, in order.
fn enum_variants(file: &str, name: &str) -> Vec<String> {
    let code = code_only(&read_file(file));
    let declaration = format!("pub enum {name} {{");
    let at = find_needle(&code, &declaration);
    if at.len() != 1 {
        panic!(
            "expected exactly one `{declaration}` in {file}, found {}",
            at.len()
        );
    }
    let open = at[0] + declaration.len() - 1;
    let close = match closing_brace(&code, open) {
        None => {
            panic!("`pub enum {name}` of {file} is not closed");
        }
        Some(index) => index,
    };
    let body = &code[open + 1..close];
    // Split at the TOP-LEVEL commas of the enum body, then take the leading
    // identifier of each segment; comments are already gone, so a segment is a
    // variant and nothing else.
    let mut held: Vec<String> = Vec::new();
    let mut segment: Vec<char> = Vec::new();
    let mut depth = 0usize;
    let mut i = 0usize;
    while i < body.len() {
        match literal_span(body, i) {
            None => {
                let c = body[i];
                if c == '(' || c == '[' || c == '{' {
                    depth += 1;
                }
                if c == ')' || c == ']' || c == '}' {
                    depth -= 1;
                }
                if c == ',' && depth == 0 {
                    held.push(variant_of_segment(&segment, file, name));
                    segment = Vec::new();
                } else {
                    segment.push(c);
                }
                i += 1;
            }
            Some(end) => {
                while i <= end {
                    segment.push(body[i]);
                    i += 1;
                }
            }
        }
    }
    held.push(variant_of_segment(&segment, file, name));
    held.retain(|variant| !variant.is_empty());
    let mut sorted: Vec<String> = held.to_vec();
    sorted.sort();
    sorted.dedup();
    if sorted.len() != held.len() {
        panic!("`pub enum {name}` of {file} carries the same variant twice");
    }
    held
}

/// The leading identifier of one comma-separated segment of an enum body, which
/// must be nothing but a variant name and its payload.
fn variant_of_segment(segment: &[char], file: &str, name: &str) -> String {
    let mut i = 0usize;
    while i < segment.len() && segment[i].is_whitespace() {
        i += 1;
    }
    let mut end = i;
    while end < segment.len() && (segment[end].is_alphanumeric() || segment[end] == '_') {
        end += 1;
    }
    let ident: String = segment[i..end].iter().collect();
    if ident.is_empty() {
        let shown: String = segment.iter().collect::<String>();
        let trimmed = shown.trim();
        if trimmed.is_empty() {
            return String::new();
        }
        panic!("cannot read a variant of `pub enum {name}` in {file} from [{trimmed}]");
    }
    ident
}

/// The text of a repo file, found through `CARGO_MANIFEST_DIR` of this package
/// so no working directory is ever trusted.
fn read_file(when: &str) -> String {
    match std::fs::read_to_string(repo_path(when)) {
        Err(reason) => {
            panic!("cannot read {when}: {reason}");
        }
        Ok(text) => text,
    }
}

/// `<workspace root>/<when>`: this package is `tests/`, so its parent is the
/// workspace root. Never a path relative to the working directory.
fn repo_path(when: &str) -> PathBuf {
    let manifest = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    match manifest.parent() {
        None => {
            panic!(
                "{} has no parent to hang the workspace root on",
                manifest.display()
            );
        }
        Some(root) => root.join(when.to_string()).to_path_buf(),
    }
}
