//! Monthly statistics and the biggest spendings of a store — plan item 5.4,
//! the third and fourth built-in analyses of requirement 005
//! (`doc/architecture/architecture.md`, "Analysis": "monthly statistics,
//! biggest spendings"). They live in ONE module because they share the
//! month/aggregation
//! shape and belong to one plan item.
//!
//! Like [`crate::technical::analyse_categories::income_expense_by_category`]
//! and [`crate::technical::analyse_cashflow::cash_flow`] neither analysis
//! reads a store on its own: [`monthly_stats`] and
//! [`biggest_spendings`] take the entries
//! [`crate::technical::view::read_view`] already derived and hand back one
//! [`crate::domain::result::Table`]. They perform no I/O and write nothing, so
//! two runs over the same store return the same numbers and rows (Q1).
//!
//! CATEGORY-FREE ON PURPOSE: neither table classifies anything. This module
//! reads NEITHER the category tree NOR a `Classification` — a month's numbers
//! and the list of largest expenses depend on the amounts alone.
//!
//! MONTHS AND THE YEAR FILTER (planning decision 10 reused): a month is the
//! `YYYY-MM` prefix `&date[..7]` of the canonical `YYYY-MM-DD` date
//! ([`crate::domain::transaction`]); the year filter is
//! [`crate::technical::analyse_categories::belongs_to_year`], the ONE year
//! filter of this phase, not a second one. Months are emitted ASCENDING
//! (lexicographic on the ISO key is chronological) and are NOT padded.
//!
//! THE AVERAGE EXPENSE (planning decision 13): `average expense (truncated)`
//! is the sum of the month's negative amounts divided by the number of that
//! month's EXPENSE transactions — not the transaction count — with `i64`
//! division, which in Rust truncates toward zero. A month whose transactions
//! are all income therefore has expense `0` and average `0`, never a divide-
//! by-zero panic. The truncation is part of the column header itself because
//! Q1 forbids floats and no exact form of an average exists.
//!
//! THE BIGGEST SPENDINGS (planning decision 14): the row set is EXPENSES ONLY
//! (`amount < 0`) of the filtered year — an income row is never a "spending".
//! Sorted by [`i64`]::checked_abs magnitude DESCENDING; the magnitude of
//! `i64::MIN` does not fit an `i64` and [`i64`]::`checked_abs` yields `None`
//! for it — `.abs()` is never used, and such a row orders FIRST, as if it had
//! the largest magnitude (it is the largest possible expense). On equal
//! magnitude the tie breaks by `date` ascending, then `description`
//! ascending, then `id` ascending — a TOTAL order, so identical input always
//! yields the identical sequence (Q1). `top` caps the row count; `top = 0`
//! yields zero rows under a present header, and fewer expenses than `top`
//! show all of them.
//!
//! OVERFLOW (Q1 exactness, planning decision 34): every fold of the monthly
//! table — the income sum, the expense sum — uses [`i64`]::checked_add. From
//! the first money column whose fold exceeded `i64` on, the row carries
//! [`crate::domain::result::Cell::Text`] `"overflow"` markers instead of
//! numbers and enters through the table's public `rows` field, because
//! [`crate::domain::result::add_row`] would reject the kind mismatch; the
//! [`crate::domain::result::money_sum`] of that column then refuses with
//! `NotMoney` — the signal plan 5.8 logs as a warning. No row is dropped, no
//! number wraps around. The biggest-spendings table sums nothing at all, so
//! it has no overflowing fold to begin with.

use super::analyse_categories::belongs_to_year;
use super::view;
use crate::domain::result;
use crate::domain::result::Cell;
use crate::domain::result::Kind;
use crate::domain::result::Table;
use crate::domain::result::add_row;

/// The canonical slug of the monthly-statistics analysis: the built-in name
/// the `analyze` command, the `report` document and an analysis plugin all
/// name (planning decision D-C: `monthly-stats`).
pub const NAME_MONTHLY: &str = "monthly-stats";

/// The canonical slug of the biggest-spendings analysis (planning decision
/// D-C: `biggest-spendings`).
pub const NAME_BIGGEST: &str = "biggest-spendings";

/// The default number of biggest spendings a report shows (planning decision
/// 14): the ten largest expenses of the filtered year.
pub const TOP_DEFAULT: usize = 10;

/// The marker text an overflowed monthly row carries in place of a number
/// (planning decision 34, the same convention and constant text as
/// [`crate::technical::analyse_categories`] and
/// [`crate::technical::analyse_cashflow`]).
const OVERFLOW_MARKER: &str = "overflow";

/// The length of the month key `YYYY-MM` cut from the stored `YYYY-MM-DD`
/// date; the fifth character (`-`) is what [`belongs_to_year`] checks too.
const MONTH_KEY_LEN: usize = 7;

/// The monthly-statistics table: per month the transaction count, income,
/// expense and the truncated average expense.
///
/// The buckets: an entry of the year (its date passes [`belongs_to_year`])
/// falls into the month `&date[..7]` of its date. Income is the sum of the
/// positive amounts, expense the sum of the negative ones (kept NEGATIVE),
/// `transactions` the count of ALL transactions of the month, and the average
/// expense is `expense / (number of expense transactions)` with `i64`
/// division truncating toward zero — `0` when the month holds no expense
/// transaction (planning decision 13; the column header names the
/// truncation).
///
/// A month with no transaction has NO row (months are not padded). The table
/// name carries the year when one was given, e.g. `"monthly statistics 2024"`
/// (planning decision 16).
pub fn monthly_stats(entries: &[view::Entry], year: Option<i64>) -> result::Table {
    let suffix = match year {
        None => String::new(),
        Some(value) => {
            format!(" {value}")
        }
    };
    let mut table = result::table(
        &format!("monthly statistics{suffix}"),
        &[
            ("month", Kind::Text),
            ("transactions", Kind::Count),
            ("income", Kind::Money),
            ("expense", Kind::Money),
            ("average expense (truncated)", Kind::Money),
        ],
    );
    let mut months = Vec::<Month>::new();
    for entry in entries.iter() {
        let date = entry.transaction.date.as_str();
        if !belongs_to_year(date, year) {
            continue;
        }
        // The month key is the `YYYY-MM` prefix of the canonical date. A date
        // short enough to have no such prefix cannot come from the store
        // (`crate::domain::transaction` stores canonical dates only); skipping
        // the entry keeps this function free of any panic on a caller hand-
        // built entry.
        let key = match date.get(..MONTH_KEY_LEN) {
            None => {
                continue;
            }
            Some(key) => key,
        };
        let month = month_with(&mut months, key);
        add_amount(&mut month.totals, entry.transaction.money.amount);
    }
    // Ascending: lexicographic order on the ISO key IS chronological order.
    months.sort_by(|left, right| left.key.cmp(&right.key));
    for month in months.iter() {
        push_month_row(&mut table, &month.key, &month.totals);
    }
    return table;
}

/// The biggest-spendings table: the `top` largest expenses of the filtered
/// year, one row per expense (`date`, `description`, `amount`).
///
/// The row set holds EXPENSES ONLY (`amount < 0`): an income row is never a
/// "spending" (planning decision 14). The rows are sorted by magnitude
/// ([`i64`]::checked_abs of the amount) DESCENDING; `None` — the magnitude of
/// `i64::MIN` does not fit an `i64`, and `.abs()` is never used — orders
/// FIRST. Equal magnitude breaks to `date` ascending, then `description`
/// ascending, then `id` ascending, a total order, so the same input always
/// produces the same sequence (Q1).
///
/// `top` caps the row count: `top = 0` yields zero rows under the present
/// header, and when fewer expenses exist than `top`, all are shown. The table
/// name carries the year when one was given, e.g. `"biggest spendings 2024"`
/// (planning decision 16; that is the display text of the doc example
/// `doc/architecture/plugin-protocol.md`, too).
pub fn biggest_spendings(entries: &[view::Entry], year: Option<i64>, top: usize) -> result::Table {
    let suffix = match year {
        None => String::new(),
        Some(value) => {
            format!(" {value}")
        }
    };
    let mut table = result::table(
        &format!("biggest spendings{suffix}"),
        &[
            ("date", Kind::Date),
            ("description", Kind::Text),
            ("amount", Kind::Money),
        ],
    );
    let mut spendings = Vec::<&view::Entry>::new();
    for entry in entries.iter() {
        // Expenses only; a zero amount is neutral, neither income nor a
        // spending, and is not shown either.
        if entry.transaction.money.amount >= 0 {
            continue;
        }
        if !belongs_to_year(&entry.transaction.date, year) {
            continue;
        }
        spendings.push(entry);
    }
    spendings.sort_by(|left, right| spendings_order(left, right));
    // `top` beyond the expense count simply keeps all rows; `top == 0` leaves
    // the header-only table.
    spendings.truncate(top);
    for entry in spendings.iter() {
        let row = vec![
            Cell::Date(entry.transaction.date.to_string()),
            Cell::Text(entry.transaction.description.to_string()),
            Cell::Money(entry.transaction.money.amount),
        ];
        // Three cells, one per column, of the three pinned kinds: the check
        // inside `add_row` cannot fail here, and there is nothing else an
        // analysis that returns a table could do with the typed rejection.
        // The call runs in EVERY build (it is the row's ONE entry), only the
        // assertion is debug: a debug build PANICS on the impossible row that
        // would name a bug at THIS call site, a release build adds the row and
        // discards the outcome — exactly what the swallowed `match` did.
        let outcome = add_row(&mut table, row);
        debug_assert_eq!(outcome, Ok(()));
    }
    return table;
}

/// The TOTAL order of two expense rows: magnitude (checked_abs) descending —
/// `None`, i.e. the unrepresentable magnitude of `i64::MIN`, first — then
/// `date` ascending, then `description` ascending, then `id` ascending
/// (planning decision 14).
///
/// The tie-break reaching the `id` is what makes the sequence deterministic:
/// the duplicate fixture pair (`80c63211a8` and `80c63211a8#2`, both `-1500`,
/// same date and description) orders by the bare id first, because `#`
/// (`0x23`) sorts before a digit (`0x30`…`0x39`) and the bare id is a prefix
/// of the suffixed one. Only called for expenses, so `checked_abs` of a
/// `Some` value is its positive magnitude; equal magnitudes of expenses are
/// equal amounts.
fn spendings_order(left: &view::Entry, right: &view::Entry) -> std::cmp::Ordering {
    // `.abs()` panics on i64::MIN (the debug overflow check) and is never
    // used here: checked_abs is the pinned mechanism, and its None —
    // i64::MIN, the largest expense that can exist — orders first.
    let left_magnitude = left.transaction.money.amount.checked_abs();
    let right_magnitude = right.transaction.money.amount.checked_abs();
    match (left_magnitude, right_magnitude) {
        (None, None) => {}
        (None, Some(_)) => {
            return std::cmp::Ordering::Less;
        }
        (Some(_), None) => {
            return std::cmp::Ordering::Greater;
        }
        (Some(left_value), Some(right_value)) => {
            // Descending on the magnitude.
            let by_magnitude = right_value.cmp(&left_value);
            if by_magnitude != std::cmp::Ordering::Equal {
                return by_magnitude;
            }
        }
    }
    let by_date = left.transaction.date.cmp(&right.transaction.date);
    if by_date != std::cmp::Ordering::Equal {
        return by_date;
    }
    let by_description = left
        .transaction
        .description
        .cmp(&right.transaction.description);
    if by_description != std::cmp::Ordering::Equal {
        return by_description;
    }
    return left.transaction.id.cmp(&right.transaction.id);
}

/// The sums of one month, and which folds of it exceeded `i64`.
///
/// An overflowed sum is NOT read, only the marker cells are written; the
/// partial value stays in the field purely so the struct needs no `Option`.
#[derive(Copy, Clone)]
struct Totals {
    income: i64,
    expense: i64,
    count: i64,
    expense_count: i64,
    income_overflowed: bool,
    expense_overflowed: bool,
}

/// A month key (`YYYY-MM`) and the transactions that fall in it. A month only
/// ever becomes a bucket when a transaction lands in it — an empty month is
/// never synthesised.
struct Month {
    key: String,
    totals: Totals,
}

/// The bucket with that month key, appended on first use.
fn month_with<'a>(months: &'a mut Vec<Month>, key: &str) -> &'a mut Month {
    let index = match months.iter().position(|month| month.key == key) {
        Some(index) => index,
        None => {
            months.push(Month {
                key: key.to_string(),
                totals: Totals {
                    income: 0,
                    expense: 0,
                    count: 0,
                    expense_count: 0,
                    income_overflowed: false,
                    expense_overflowed: false,
                },
            });
            months.len() - 1
        }
    };
    return &mut months[index];
}

/// Fold one amount into a month's sums, exactly, with [`i64`]::checked_add.
/// Income sums the positive amounts, expense the negative ones (kept
/// negative); a zero amount contributes to neither sum. `count` counts ALL
/// transactions of the month, `expense_count` only the negative ones — the
/// average divides by the latter (planning decision 13).
///
/// A count fold never reaches `i64::MAX` for a slice that exists in memory
/// (every entry needs at least one byte, so the slice length stays far below
/// `i64::MAX`); should the impossible nevertheless happen, the count simply
/// keeps its last value rather than wrapping — the plan pins markers for
/// MONEY folds only, and the money sums are unaffected by it.
fn add_amount(totals: &mut Totals, amount: i64) {
    if amount > 0 {
        match totals.income.checked_add(amount) {
            Some(sum) => {
                totals.income = sum;
            }
            None => {
                totals.income_overflowed = true;
            }
        }
    } else if amount < 0 {
        match totals.expense.checked_add(amount) {
            Some(sum) => {
                totals.expense = sum;
            }
            None => {
                totals.expense_overflowed = true;
            }
        }
        match totals.expense_count.checked_add(1) {
            Some(count) => {
                totals.expense_count = count;
            }
            None => {}
        }
    }
    match totals.count.checked_add(1) {
        Some(count) => {
            totals.count = count;
        }
        None => {}
    }
}

/// The truncated average expense of a month: the expense sum divided by the
/// number of its EXPENSE transactions (decision 13 — NOT the transaction
/// count), `i64` division which in Rust truncates toward zero, and `0` when
/// the month holds no expense transaction (never a divide-by-zero). The
/// dividend is negative and the divisor positive, so the truncation moves
/// toward zero, e.g. `-148282 / 5` is `-29656`, not `-29657`.
fn average_expense(totals: &Totals) -> i64 {
    if totals.expense_count == 0 {
        return 0;
    }
    return totals.expense / totals.expense_count;
}

/// Add the row of one month: the month key, the transaction count, income,
/// expense and the truncated average expense — or, when a money fold of this
/// month exceeded `i64`, the pinned `overflow` marker row.
///
/// When the row is whole numbers it goes through [`add_row`]; a marker row
/// enters through `table.rows` DIRECTLY because `add_row` would reject the
/// kind mismatch (planning decision 34 — the pinned convention of T2/T3):
/// from the first overflowed money column on the money cells carry
/// [`OVERFLOW_MARKER`]; cells before it keep their exact numbers (the count
/// cell is never a money fold and stays exact). `money_sum` on a marked
/// column then refuses with `NotMoney` — the signal plan 5.8 logs.
fn push_month_row(table: &mut Table, key: &str, totals: &Totals) {
    if !totals.income_overflowed && !totals.expense_overflowed {
        let row = vec![
            Cell::Text(key.to_string()),
            Cell::Count(totals.count),
            Cell::Money(totals.income),
            Cell::Money(totals.expense),
            Cell::Money(average_expense(totals)),
        ];
        // Five cells, one per column, of the five pinned kinds: the check
        // inside `add_row` cannot fail here, and there is nothing else an
        // analysis that returns a table could do with the typed rejection.
        // The call runs in EVERY build (it is the row's ONE entry), only the
        // assertion is debug: a debug build PANICS on the impossible row that
        // would name a bug at THIS call site, a release build adds the row and
        // discards the outcome — exactly what the swallowed `match` did.
        let outcome = add_row(table, row);
        debug_assert_eq!(outcome, Ok(()));
        return;
    }
    // The money columns are income (2), expense (3), average (4); the first
    // broken fold starts the marker run (decision 34, exactly as in
    // `analyse_cashflow`). An overflowed expense sum makes the average
    // unreadable, so the average is only computed in the whole-number branch.
    let marker_from: usize = if totals.income_overflowed { 2 } else { 3 };
    let cells: Vec<Cell> = vec![
        Cell::Text(key.to_string()),
        Cell::Count(totals.count),
        marker_or_money(2, marker_from, totals.income),
        marker_or_money(3, marker_from, totals.expense),
        marker_or_money(4, marker_from, 0),
    ];
    table.rows.push(cells);
}

/// The cell at money-column index `index` of an overflow-marked month row:
/// the marker text from `marker_from` (the first broken money column) on, the
/// exact number before it.
fn marker_or_money(index: usize, marker_from: usize, value: i64) -> Cell {
    if index >= marker_from {
        return Cell::Text(OVERFLOW_MARKER.to_string());
    }
    return Cell::Money(value);
}

// ============================================================================
// Tests: a scratch store the test builds and removes. The fixture texts are
// copied HERE (the consts of `view.rs`, `analyse_categories.rs` and
// `analyse_cashflow.rs` are `#[cfg(test)]`-private to their modules and
// cannot be reused), verbatim from `testdata/`.
// ============================================================================

/// The SCRATCH PARENT of THIS module, module-private like every other
/// module's (`test-scratch-view`, `test-scratch-analyse-categories`,
/// `test-scratch-analyse-cashflow`, …), so no other module's cleanup can ever
/// delete this test's scratch tree.
#[cfg(test)]
const SCRATCH_PARENT: &str = "test-scratch-analyse-stats";

/// The scratch ROOT of one test PROCESS: `test-scratch-analyse-stats/p<process
/// id>`. The module-private parent alone is NOT collision-proof: `cargo test`
/// runs the test binary with the PACKAGE directory as its working directory,
/// so TWO concurrent `cargo test` runs of this workspace (GitHub issue #11)
/// read and write the SAME `test-scratch-analyse-stats/<name>`; the PROCESS
/// ID segment is what no other run can name. It sits BELOW the module's own
/// parent, so the module-private-parent rule and the hygiene gate both hold.
#[cfg(test)]
fn scratch_root() -> std::path::PathBuf {
    return std::path::PathBuf::from(SCRATCH_PARENT).join(format!("p{}", std::process::id()));
}

/// The scratch MACHINERY of this module — its OWN copy, like every other
/// module's, so no module's test setup depends on another module's file: a
/// DEAD-PID SWEEP of the scratch parent plus a creation that is ROBUST and,
/// if it cannot be made robust, FAILS LOUD. Both exist because of the flake
/// the cycle-2 review reproduced under genuinely concurrent
/// `cargo test --workspace` runs of GitHub issue #11.

/// How many times [`create_scratch_dir`] tries to build its directory, and
/// how many milliseconds it waits between two attempts. The retry SHAPE is
/// the one `transport_cfg.rs`'s `scratch_dir` proved against the
/// parent-level race of the review of plan item 3.6b; the VERIFICATION of
/// the leaf after every attempt and the fail-loud at the end are what the
/// cycle-2 review of GitHub issue #11 added. FIVE attempts BOUND the loop
/// so a genuine failure cannot spin, and the sleep sits ONLY between two
/// attempts.
#[cfg(test)]
const SCRATCH_CREATE_ATTEMPTS: u64 = 5;

/// Milliseconds [`create_scratch_dir`] waits before it retries.
#[cfg(test)]
const SCRATCH_CREATE_SLEEP_MS: u64 = 20;

/// Sweep this module's scratch PARENT down to the `p<pid>` segments of
/// processes that are GONE (GitHub issue #11, cycle-2 review). A run that
/// crashed or was killed never runs its own cleanup, so its whole segment
/// stays below the parent forever and the hygiene gate (`find . -name
/// 'test-scratch*'` reads EMPTY) remains broken until someone deletes the
/// residue by hand. The sweep therefore runs at the entry of EVERY creation
/// of this module. It removes NOTHING but an entry whose WHOLE name is
/// `p<digits>` whose `/proc/<pid>` entry is gone — read IMMEDIATELY before
/// the removal, so the segment of a LIVE process (another concurrent
/// `cargo test` run of this workspace, or this very process's own segment)
/// is never reachable. If `/proc` cannot be read at all, liveness cannot be
/// told and the sweep does NOTHING rather than guess.
#[cfg(test)]
fn sweep_dead_scratch_segments() {
    match std::fs::metadata("/proc") {
        Err(_) => return,
        Ok(_) => {}
    }
    let siblings: Vec<std::path::PathBuf> =
        match std::fs::read_dir(std::path::PathBuf::from(SCRATCH_PARENT)) {
            Err(_) => return,
            Ok(entries) => {
                let mut paths = Vec::<std::path::PathBuf>::new();
                for entry in entries {
                    match entry {
                        Err(_) => {}
                        Ok(one) => paths.push(one.path()),
                    }
                }
                paths
            }
        };
    for path in siblings.into_iter() {
        let name = match path.file_name() {
            None => continue,
            Some(given) => given.to_string_lossy().to_string(),
        };
        // ONLY the whole name `p<digits>` is a candidate: a stray file
        // or the name of an older layout in this parent is left exactly
        // where it is.
        let digits = match name.strip_prefix("p") {
            None => continue,
            Some(rest) => rest,
        };
        if digits.is_empty() || !digits.chars().all(|c| c.is_ascii_digit()) {
            continue;
        }
        let pid = match digits.parse::<u32>() {
            Err(_) => continue,
            Ok(number) => number,
        };
        if pid == std::process::id() {
            continue;
        }
        // `/proc/<pid>` read again IMMEDIATELY before the removal: only a
        // pid with NO entry ANY MORE counts as dead. The window in
        // which the kernel hands that exact pid NUMBER to a new process
        // between this check and the removal cannot be closed from user
        // space and is inherited by any pid-based sweep on Linux — which
        // is exactly why this sweep is a HYGIENE mechanism (reclaiming
        // crash residue) and NEVER something a test's correctness
        // depends on.
        match std::fs::metadata(format!("/proc/{pid}")) {
            Ok(_) => continue,
            Err(_) => {}
        }
        match std::fs::remove_dir_all(&path) {
            Err(_) => {}
            Ok(_) => {}
        }
    }
}

/// Create `dir` TOGETHER WITH every missing segment above it, VERIFY the
/// leaf after every attempt, retry BOUNDED, and FAIL LOUD if it never
/// appears — the fix of the reproduced cycle-2 flake of GitHub issue #11. A
/// SIBLING test's cleanup does an EMPTY-CHECK-then-remove of the
/// TRANSIENTLY EMPTY `p<pid>` root (and then of the parent) while this test
/// sits INSIDE `create_dir_all`, so the segment under our feet vanishes
/// mid-call and the child creation dies with ENOENT. The swallowed
/// `Err(_) => {}` of the creation helper turned that into the failure the
/// reviewer saw: the test RAN WITH NO DIRECTORY AT ALL and failed its own
/// read-back. `create_dir_all` RECREATES the missing segments, so ONE MORE
/// ATTEMPT succeeds; at most [`SCRATCH_CREATE_ATTEMPTS`] attempts BOUND the
/// loop, [`SCRATCH_CREATE_SLEEP_MS`] milliseconds separate them, the leaf is
/// CHECKED after every attempt, and a leaf still missing at the end PANICS
/// naming the directory — so no test of this module can run against a
/// scratch directory that is not there.
#[cfg(test)]
fn create_scratch_dir(dir: &std::path::Path) {
    sweep_dead_scratch_segments();
    let mut tries: u64 = 0;
    while tries < SCRATCH_CREATE_ATTEMPTS {
        match std::fs::create_dir_all(dir) {
            Err(_) => {}
            Ok(_) => {}
        }
        if dir.is_dir() {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(SCRATCH_CREATE_SLEEP_MS));
        tries += 1;
    }
    panic!(
        "cannot create the analyse stats test scratch directory after {SCRATCH_CREATE_ATTEMPTS} attempts: {}",
        dir.display()
    );
}

/// A scratch store below `test-scratch-analyse-stats/p<pid>/<name>`; the test
/// removes it with [`remove_scratch`] before it finishes.
#[cfg(test)]
fn make_store(name: &str) -> std::path::PathBuf {
    let store = scratch_root().join(name);
    create_scratch_dir(&store);
    return store;
}

/// Write `text` to `<store>/<rel>`, creating the directory of `rel` (the
/// `rules/` subdirectory) first.
#[cfg(test)]
fn write_file(store: &std::path::PathBuf, rel: &str, text: &str) {
    let path = store.join(rel);
    match path.parent() {
        None => {}
        Some(parent) => match std::fs::create_dir_all(parent) {
            Err(reason) => {
                panic!("cannot create an analysis fixture directory: {reason}");
            }
            Ok(_) => {}
        },
    }
    match std::fs::write(&path, text) {
        Err(reason) => {
            panic!("cannot write an analysis fixture: {reason}");
        }
        Ok(_) => {}
    }
}

/// Remove the scratch store: its fixture files, its `rules/` directory, the
/// store directory, and this module's OWN parent (`SCRATCH_PARENT`) once the
/// last analysis test finished (still in use while other tests of this module
/// run, so a failure is ignored; no OTHER module shares that parent).
#[cfg(test)]
fn remove_scratch(store: std::path::PathBuf) {
    for name in [
        "transactions.csv",
        "overrides.csv",
        "annotations.csv",
        "categories.csv",
        "rules/10-built-in.rules",
    ] {
        match std::fs::remove_file(&store.join(name)) {
            Err(_) => {}
            Ok(_) => {}
        }
    }
    match std::fs::remove_dir(&store.join("rules")) {
        Err(_) => {}
        Ok(_) => {}
    }
    match std::fs::remove_dir(&store) {
        Err(_) => {}
        Ok(_) => {}
    }
    // The process segment first, then the module's own EMPTY parent: both
    // best effort (a sibling test of this module still running keeps the
    // directory non-empty, so the removal is simply REFUSED).
    match std::fs::remove_dir(scratch_root()) {
        Err(_) => {}
        Ok(_) => {}
    }
    match std::fs::remove_dir(std::path::PathBuf::from(SCRATCH_PARENT)) {
        Err(_) => {}
        Ok(_) => {}
    }
}

/// The verbatim text of `testdata/rules/sample.rules`. Neither analysis reads
/// it — neither table classifies anything; it is here so the fixture store is
/// the SAME store as T2's and T3's, proving the analyses ignore it.
#[cfg(test)]
const FIXTURE_SAMPLE_RULES_TEXT: &str = r#"# Phin sample rules -- one rule per line: pattern -> category
# '#' starts a comment, empty lines are ignored, file order = precedence.
# The exact pattern syntax is finalised in plan item 1.5; this sample
# shows literal, word-list and regex patterns.

REWE MARKT -> food:supermarket
ALDI -> food:supermarket
LIDL -> food:supermarket
ZUR LEITZ -> food:restaurant
CAFETARIA -> food:restaurant
TAXI -> finance:expense:transport
BOOKS ONLINE -> leisure:books
AMAZON MARKETPLACE -> leisure:games
regex:^PAYMENT TO -> finance:income
CLIENT PAYMENT -> finance:income
"#;

/// The verbatim text of `testdata/categories.csv`. Neither analysis reads it —
/// not one number comes from the category tree — it is the fixture store's
/// proof of that.
#[cfg(test)]
const FIXTURE_CATEGORIES_TEXT: &str = r#"# Phin categories -- tree of parent:child names, order is preserved.
# columns: parent;name
;food
;finance
;leisure
food;supermarket
food;restaurant
finance;income
finance;expense
expense;transport
expense;utilities
leisure;books
leisure;games
"#;

/// The verbatim text of `testdata/transactions.csv`: the four `#` preamble
/// comment lines, then the 22 real rows, each line ending with LF.
#[cfg(test)]
const FIXTURE_TRANSACTIONS_TEXT: &str = r#"# Phin transactions -- append-only facts, never edited in place.
# columns: id;date;amount;currency;description;counterparty;source
# amount is an integer in minor units (cents); negative = expense.
# dates are normalised to YYYY-MM-DD; id = short content hash.
39945b2fed;2024-01-03;-3999;EUR;REWE MARKT 12;REWE MARKET;bank_a.pdf
f596357483;2024-01-09;-5990;EUR;DINNER ZUR LEITZ;ZUR LEITZ;bank_a.pdf
dc0db110c4;2024-01-15;42000;EUR;PAYMENT TO TOBIAS;TAXI BERLIN;bank_a.pdf
3d7478d7cc;2024-01-21;-1847;EUR;BOOKS ONLINE;THONIX;bank_a.pdf
2b5a9d2799;2024-01-24;-123456;EUR;MEGA MART 04;MEGA MART;bank_a.pdf
7a8051207a;2024-01-28;-12990;EUR;LIDL 0815;LIDL;bank_a.pdf
a86d11da9a;2024-02-03;-8990;EUR;ALDI 4711;ALDI;bank_b1.pdf
140ef279a4;2024-02-11;-2500;EUR;"TAXI AIRPORT; NIGHT";TAXI BERLIN;bank_b1.pdf
e86f3fc214;2024-02-17;85000;EUR;CLIENT PAYMENT;ALICE;bank_b1.pdf
fbd45cccf1;2024-02-24;-3456;EUR;REWE MARKT 12;REWE MARKET;bank_b1.pdf
58ed99aa4c;2024-03-02;-1590;EUR;CAFETARIA;CAFETARIA;bank_b2.pdf
80c63211a8;2024-03-05;-1500;EUR;REWE MARKT 12;REWE MARKET;bank_b2.pdf
80c63211a8#2;2024-03-05;-1500;EUR;REWE MARKT 12;REWE MARKET;bank_b2.pdf
5b35bef1fd;2024-03-19;-6789;EUR;AMAZON MARKETPLACE;AMZN;bank_b2.pdf
79caf386d4;2024-04-02;2599;EUR;LEGO STORE DE;LEGO STORE;mail_paypal.mbox
4fd4783f1e;2024-04-05;-1999;EUR;NETFLIX.COM;NETFLIX;mail_paypal.mbox
30fc834ea9;2024-04-09;899;EUR;BAKERY BERLIN;BAKERY BERLIN;mail_paypal.mbox
bad5886754;2024-04-12;-4500;EUR;STEAM PURCHASE;VALVE;mail_paypal.mbox
0cfe0127e0;2024-04-15;12000;EUR;CLIENT PAYMENT;ALICE;mail_paypal.mbox
3d3a5287f1;2024-04-18;-799;EUR;BOOKS ONLINE;THONIX;mail_paypal.mbox
06113c369c;2024-04-21;3450;EUR;"SUPERMARKET; DELICATES";DELICATES;mail_paypal.mbox
f9aeec83dc;2024-04-26;-2999;EUR;"TAXI AIRPORT; NIGHT";TAXI BERLIN;mail_paypal.mbox
"#;

/// The fixture store of `testdata/`: the SAME 22 transactions and the same
/// side files as T2's and T3's fixture store; these analyses read only the
/// transactions.
#[cfg(test)]
fn fill_fixture_store(store: &std::path::PathBuf) {
    write_file(store, "transactions.csv", FIXTURE_TRANSACTIONS_TEXT);
    write_file(store, "rules/10-built-in.rules", FIXTURE_SAMPLE_RULES_TEXT);
    write_file(store, "categories.csv", FIXTURE_CATEGORIES_TEXT);
}

/// The rows of the monthly table as `(month, transactions, income, expense,
/// average expense)`, the five pinned cells of every row of this analysis.
/// Money cells are read as the minor units the table holds, the count cell as
/// its whole number; a marker row fails the test rather than being silently
/// read as a number.
#[cfg(test)]
fn monthly_rows_of(table: &Table) -> Vec<(String, i64, i64, i64, i64)> {
    let mut found = Vec::<(String, i64, i64, i64, i64)>::new();
    for row in table.rows.iter() {
        if row.len() != 5 {
            panic!("A TEST TABLE ROW MUST HOLD FIVE CELLS: {row:?}");
        }
        let month = row_text(&row[0]);
        let transactions = count_cell(1, &row[1]);
        let income = money_cell(2, &row[2]);
        let expense = money_cell(3, &row[3]);
        let average = money_cell(4, &row[4]);
        found.push((month, transactions, income, expense, average));
    }
    return found;
}

/// The rows of the biggest-spendings table as `(date, description, amount)`,
/// the three pinned cells of every row. The date cell must really be a
/// `Cell::Date` (T5 renders and T10 round-trips the type), so a plain text
/// cell fails the test.
#[cfg(test)]
fn spending_rows_of(table: &Table) -> Vec<(String, String, i64)> {
    let mut found = Vec::<(String, String, i64)>::new();
    for row in table.rows.iter() {
        if row.len() != 3 {
            panic!("A TEST TABLE ROW MUST HOLD THREE CELLS: {row:?}");
        }
        let date = date_cell(&row[0]);
        let description = row_text(&row[1]);
        let amount = money_cell(2, &row[2]);
        found.push((date, description, amount));
    }
    return found;
}

/// The amounts of the biggest-spendings table, in row order.
#[cfg(test)]
fn spending_amounts(table: &Table) -> Vec<i64> {
    let mut found = Vec::<i64>::new();
    for row in table.rows.iter() {
        if row.len() != 3 {
            panic!("A TEST TABLE ROW MUST HOLD THREE CELLS: {row:?}");
        }
        found.push(money_cell(2, &row[2]));
    }
    return found;
}

/// The text of a month or description cell, with the shape checked.
#[cfg(test)]
fn row_text(cell: &Cell) -> String {
    return match cell {
        Cell::Text(text) => text.to_string(),
        other => {
            panic!("THE TEXT CELL MUST BE TEXT: {other:?}")
        }
    };
}

/// The canonical date of a date cell: a `Cell::Date` is REQUIRED, the kind
/// T5's renderer and T10's round trip depend on.
#[cfg(test)]
fn date_cell(cell: &Cell) -> String {
    return match cell {
        Cell::Date(text) => text.to_string(),
        other => {
            panic!("THE DATE CELL MUST BE A DATE CELL: {other:?}")
        }
    };
}

/// The whole number of a count cell, with the position named for a failure.
#[cfg(test)]
fn count_cell(index: usize, cell: &Cell) -> i64 {
    return match cell {
        Cell::Count(number) => *number,
        other => {
            panic!("THE CELL AT INDEX {index} MUST BE A COUNT: {other:?}")
        }
    };
}

/// The minor units of a money cell, with the position named for a failure.
#[cfg(test)]
fn money_cell(index: usize, cell: &Cell) -> i64 {
    return match cell {
        Cell::Money(amount) => *amount,
        other => {
            panic!("THE CELL AT INDEX {index} MUST BE MONEY: {other:?}")
        }
    };
}

/// A hand-built expense entry for the tie-break checks: [`crate::domain::transaction`]
/// rejects nothing stored here, and the classification is irrelevant — neither
/// analysis reads it.
#[cfg(test)]
fn expense_entry(id: &str, date: &str, amount: i64, description: &str) -> view::Entry {
    let transaction = match crate::domain::transaction::from_stored(
        id,
        date,
        amount,
        "EUR",
        description,
        "TEST",
        "test.pdf",
    ) {
        Ok(transaction) => transaction,
        Err(reason) => {
            panic!("THE HAND-BUILT TEST ENTRY MUST BE VALID: {reason:?}");
        }
    };
    return view::Entry {
        transaction,
        category: crate::domain::classify::Classification::Unknown,
    };
}

/// Hand-computed rows of the fixture store WITHOUT a year (decision D-I, the
/// numbers are pinned by the plan and derived by hand, never read back):
/// `2024-01`: 6 transactions, income 42000, expense
/// `-3999-5990-1847-123456-12990 = -148282` over 5 expense transactions,
/// average `-148282/5 = -29656` (truncating `-29656.4` toward zero).
/// `2024-02`: 4 transactions, income 85000, expense `-8990-2500-3456 =
/// -14946` over 3, average `-4982` exactly.
/// `2024-03`: 4 transactions, income 0, expense `-1590-1500-1500-6789 =
/// -11379` over 4, average `-2844` (truncating `-2844.75`).
/// `2024-04`: 8 transactions, income `2599+899+12000+3450 = 18948`, expense
/// `-1999-4500-799-2999 = -10297` over 4, average `-2574` (truncating
/// `-2574.25`). The expense sums are T3's hand-added monthly sums, the same
/// 22 fixture rows; the four transaction counts add to 6+4+4+8 = 22.
#[cfg(test)]
fn expected_fixture_monthly_rows() -> Vec<(String, i64, i64, i64, i64)> {
    return vec![
        ("2024-01".to_string(), 6, 42000, -148282, -29656),
        ("2024-02".to_string(), 4, 85000, -14946, -4982),
        ("2024-03".to_string(), 4, 0, -11379, -2844),
        ("2024-04".to_string(), 8, 18948, -10297, -2574),
    ];
}

#[test]
fn fixture_monthly_stats_are_hand_computed() {
    let store = make_store("analyse-stats-monthly-fixture");
    fill_fixture_store(&store);
    let view = view::read_view(&store);
    let table = monthly_stats(&view.entries, None);
    // Display name: no year, so no suffix (decision 16).
    assert!(table.name == "monthly statistics");
    assert!(
        result::header(&table)
            == vec![
                "month".to_string(),
                "transactions".to_string(),
                "income".to_string(),
                "expense".to_string(),
                "average expense (truncated)".to_string(),
            ]
    );
    assert!(table.rows.len() == 4);
    assert_eq!(monthly_rows_of(&table), expected_fixture_monthly_rows());
    // The average divides by the EXPENSE count, per row, each truncation
    // hand-computed (decision 13): -148282/5 = -29656 (of -29656.4),
    // -14946/3 = -4982 exact, -11379/4 = -2844 (of -2844.75),
    // -10297/4 = -2574 (of -2574.25) — all truncated toward zero.
    assert!(monthly_rows_of(&table)[0].4 == -29656);
    assert!(monthly_rows_of(&table)[1].4 == -4982);
    assert!(monthly_rows_of(&table)[2].4 == -2844);
    assert!(monthly_rows_of(&table)[3].4 == -2574);
    // THE YEAR FILTER OVER THE FIXTURE, the pair of assertions the review of
    // plan 5.4 found missing (T13 sweep, test-only addition: every fixture row
    // is 2024, so a `Some(2023)` run must leave the header standing ALONE).
    // [`belongs_to_year`] says NO to the other year, and the stats for that
    // year hold no row.
    assert!(
        !belongs_to_year("2024-01-03", Some(2023)),
        "a fixture date of 2024 does not belong to 2023"
    );
    let other_year = monthly_stats(&view.entries, Some(2023));
    assert!(
        result::is_empty(&other_year),
        "the all-2024 fixture leaves the 2023 table with no row at all"
    );
    assert_eq!(
        result::header(&other_year),
        vec![
            "month".to_string(),
            "transactions".to_string(),
            "income".to_string(),
            "expense".to_string(),
            "average expense (truncated)".to_string(),
        ]
    );
    remove_scratch(store);
}

#[test]
fn top_n_with_ties_is_deterministic() {
    let store = make_store("analyse-stats-biggest-topn");
    fill_fixture_store(&store);
    let view = view::read_view(&store);
    // Hand-computed top 3 of the 16 fixture expenses: the magnitudes 123456,
    // 12990 and 8990 are the three largest.
    let top_three = biggest_spendings(&view.entries, None, 3);
    assert_eq!(
        spending_rows_of(&top_three),
        vec![
            (
                "2024-01-24".to_string(),
                "MEGA MART 04".to_string(),
                -123456
            ),
            ("2024-01-28".to_string(), "LIDL 0815".to_string(), -12990),
            ("2024-02-03".to_string(), "ALDI 4711".to_string(), -8990),
        ]
    );
    // Hand-computed top 10 magnitudes of the fixture: 123456, 12990, 8990,
    // 6789, 5990, 4500, 3999, 3456, 2999, 2500 — all distinct, no tie here.
    let top_ten = biggest_spendings(&view.entries, None, TOP_DEFAULT);
    assert_eq!(
        spending_amounts(&top_ten),
        vec![
            -123456, -12990, -8990, -6789, -5990, -4500, -3999, -3456, -2999, -2500,
        ]
    );
    // Deterministic: the same input, run a second time, yields the identical
    // sequence (Q1).
    let again = biggest_spendings(&view.entries, None, TOP_DEFAULT);
    assert_eq!(spending_rows_of(&again), spending_rows_of(&top_ten));
    remove_scratch(store);
}

#[test]
fn the_duplicate_pair_orders_by_id() {
    let store = make_store("analyse-stats-biggest-duplicate");
    fill_fixture_store(&store);
    let view = view::read_view(&store);
    // `top = 16`: the fixture holds exactly 16 expense rows. Hand-computed
    // magnitudes descending: 123456, 12990, 8990, 6789, 5990, 4500, 3999,
    // 3456, 2999, 2500, 1999, 1847, 1590, 1500, 1500, 799 — so the two -1500
    // rows land ADJACENT at indices 13 and 14.
    let table = biggest_spendings(&view.entries, None, 16);
    assert!(table.rows.len() == 16);
    let rows = spending_rows_of(&table);
    assert!(rows[13] == ("2024-03-05".to_string(), "REWE MARKT 12".to_string(), -1500));
    assert!(rows[14] == ("2024-03-05".to_string(), "REWE MARKT 12".to_string(), -1500));
    // The two rows carry the SAME date, description and amount, so the row
    // cells cannot tell them apart — what orders them is the total order, and
    // that order is pinned on the ids: `80c63211a8` before `80c63211a8#2`
    // (the bare id is a prefix of the suffixed id, and `#` at 0x23 sorts
    // before a digit). Checked on the two fixture entries themselves.
    let bare = expense_entry("80c63211a8", "2024-03-05", -1500, "REWE MARKT 12");
    let suffixed = expense_entry("80c63211a8#2", "2024-03-05", -1500, "REWE MARKT 12");
    assert_eq!(spendings_order(&bare, &suffixed), std::cmp::Ordering::Less);
    assert_eq!(
        spendings_order(&suffixed, &bare),
        std::cmp::Ordering::Greater
    );
    remove_scratch(store);
}

#[test]
fn month_without_expenses_has_zero_average_and_no_panic() {
    let store = make_store("analyse-stats-month-income-only");
    write_file(
        &store,
        "transactions.csv",
        "# columns: id;date;amount;currency;description;counterparty;source\n1111aaaabbbb;2024-05-10;5000;EUR;TEST INCOME;TEST;test.pdf\n",
    );
    let view = view::read_view(&store);
    let table = monthly_stats(&view.entries, None);
    // A month of income only: expense 0 and average 0, never a divide-by-
    // zero; the transaction count is still 1.
    assert_eq!(
        monthly_rows_of(&table),
        vec![("2024-05".to_string(), 1, 5000, 0, 0)]
    );
    remove_scratch(store);
}

#[test]
fn single_transaction_month() {
    let store = make_store("analyse-stats-month-single");
    write_file(
        &store,
        "transactions.csv",
        "# columns: id;date;amount;currency;description;counterparty;source\n2222aaaacccc;2024-06-01;-4000;EUR;TEST MERCHANT;TEST;test.pdf\n",
    );
    let view = view::read_view(&store);
    let table = monthly_stats(&view.entries, None);
    // One expense transaction: the average is the expense itself, -4000/1.
    assert_eq!(
        monthly_rows_of(&table),
        vec![("2024-06".to_string(), 1, 0, -4000, -4000)]
    );
    remove_scratch(store);
}

#[test]
fn empty_month_and_empty_store_yield_header_only() {
    let store = make_store("analyse-stats-empty-store");
    write_file(&store, "transactions.csv", "");
    write_file(&store, "rules/10-built-in.rules", FIXTURE_SAMPLE_RULES_TEXT);
    write_file(&store, "categories.csv", FIXTURE_CATEGORIES_TEXT);
    let view = view::read_view(&store);
    let monthly = monthly_stats(&view.entries, None);
    assert!(result::is_empty(&monthly));
    assert_eq!(
        result::header(&monthly),
        vec![
            "month".to_string(),
            "transactions".to_string(),
            "income".to_string(),
            "expense".to_string(),
            "average expense (truncated)".to_string(),
        ]
    );
    let biggest = biggest_spendings(&view.entries, None, TOP_DEFAULT);
    assert!(result::is_empty(&biggest));
    assert_eq!(
        result::header(&biggest),
        vec![
            "date".to_string(),
            "description".to_string(),
            "amount".to_string(),
        ]
    );
    remove_scratch(store);
}

#[test]
fn income_rows_never_appear_in_biggest_spendings() {
    let store = make_store("analyse-stats-biggest-income");
    fill_fixture_store(&store);
    let view = view::read_view(&store);
    // The fixture has 6 income rows and 16 expense rows (hand-counted): a
    // `top` far above the expense count shows ALL 16 expenses and not one
    // income row — every shown amount is a real expense, negative.
    let table = biggest_spendings(&view.entries, None, 100);
    assert!(table.rows.len() == 16);
    for amount in spending_amounts(&table).iter() {
        assert!(*amount < 0);
    }
    remove_scratch(store);
}

#[test]
fn names_and_slugs_are_pinned() {
    // The canonical slugs (decision D-C), the default cap (decision 14) and
    // the display-name rule (decision 16): "<base name>< year>". No store is
    // needed: the names and headers are set before any row.
    assert_eq!(NAME_MONTHLY, "monthly-stats");
    assert_eq!(NAME_BIGGEST, "biggest-spendings");
    assert_eq!(TOP_DEFAULT, 10);
    let biggest_named = biggest_spendings(&[], Some(2024), TOP_DEFAULT);
    assert!(biggest_named.name == "biggest spendings 2024");
    assert!(result::is_empty(&biggest_named));
    let monthly_named = monthly_stats(&[], Some(2024));
    assert!(monthly_named.name == "monthly statistics 2024");
    assert!(result::is_empty(&monthly_named));
    // No year, no suffix.
    assert!(biggest_spendings(&[], None, 0).name == "biggest spendings");
    assert!(monthly_stats(&[], None).name == "monthly statistics");
}

#[test]
fn biggest_spendings_top_zero_is_an_empty_table() {
    let store = make_store("analyse-stats-biggest-top-zero");
    fill_fixture_store(&store);
    let view = view::read_view(&store);
    let table = biggest_spendings(&view.entries, None, 0);
    assert!(result::is_empty(&table));
    assert!(result::header(&table).len() == 3);
    remove_scratch(store);
}

#[test]
fn i64_min_orders_first_and_abs_is_never_used() {
    // `i64::MIN` is the largest expense that can exist; its magnitude does
    // not fit an `i64`, `checked_abs` yields `None`, and the pinned order
    // puts such a row FIRST (that is the decision guarding this against a
    // `.abs()` panic — `.abs()` is never called anywhere in this module).
    // A fold never happens in the biggest-spendings table, only the order
    // matters. Hand-built entries: `view::Entry` is not `Clone`, so each
    // call gets its own pair.
    let first_pair = [
        expense_entry("2b5a9d2799", "2024-01-24", -123456, "MEGA MART 04"),
        expense_entry("5555555555", "2024-01-01", i64::MIN, "MERCHANT ONE"),
    ];
    // A `top` beyond the expense count shows ALL rows (edge case), here a
    // `top` beyond any count the store could hold.
    let shown = biggest_spendings(&first_pair, None, usize::MAX);
    assert_eq!(
        spending_rows_of(&shown),
        vec![
            (
                "2024-01-01".to_string(),
                "MERCHANT ONE".to_string(),
                i64::MIN
            ),
            (
                "2024-01-24".to_string(),
                "MEGA MART 04".to_string(),
                -123456
            ),
        ]
    );
    // The total order itself, hand-pinned: the checked_abs of `i64::MIN` is
    // `None` and `None` orders first, so the huge row is Greater against it.
    let second_pair = [
        expense_entry("2b5a9d2799", "2024-01-24", -123456, "MEGA MART 04"),
        expense_entry("5555555555", "2024-01-01", i64::MIN, "MERCHANT ONE"),
    ];
    assert_eq!(
        spendings_order(&second_pair[0], &second_pair[1]),
        std::cmp::Ordering::Greater
    );
    assert_eq!(
        spendings_order(&second_pair[1], &second_pair[0]),
        std::cmp::Ordering::Less
    );
}
