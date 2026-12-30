//! Cash flow: income, expense, net and the running balance per month — plan
//! item 5.3, the second built-in analysis of requirement 005
//! (`doc/architecture/architecture.md`, "Analysis").
//!
//! Like [`crate::technical::analyse_categories::income_expense_by_category`]
//! this does NOT read a store on its own: [`cash_flow`] takes the entries
//! [`crate::technical::view::read_view`] already derived and hands back one
//! [`crate::domain::result::Table`]. It performs no I/O and writes nothing, so
//! two runs over the same store return the same numbers (Q1).
//!
//! CATEGORY-FREE ON PURPOSE: cash flow never looks at the category tree, an
//! entry's `category` or `categories.csv`. A month's numbers only depend on
//! the amounts of the transactions in it, which is also why this module reads
//! nothing outside the entries it is given.
//!
//! MONTHS (planning decision 10 reused): a month is the `YYYY-MM` prefix
//! `&date[..7]` of the canonical `YYYY-MM-DD` date
//! ([`crate::domain::transaction`]); the year filter is
//! [`crate::technical::analyse_categories::belongs_to_year`], the ONE year
//! filter of this phase, not a second one. Months are emitted ASCENDING
//! (lexicographic on the ISO key is chronological) and are NOT padded: a store
//! whose only transactions are in February yields one row, no synthesised
//! empty months.
//!
//! THE RUNNING BALANCE (plan 5.3 "sum of income minus expenses equals final
//! balance"): `balance[n] = balance[n-1] + net[n]`, started at 0 and folded
//! over the FILTERED set only — `Some(2024)` on a store with 2023 rows starts
//! the balance at the first 2024 month and ignores 2023 entirely. A negative
//! balance is written as-is, never clamped (plan 5.3 "negative balance
//! represented (no clamp)").
//!
//! OVERFLOW (Q1 exactness, planning decision 34): every fold — the monthly
//! income/expense sums, each month's net, the running balance — uses
//! [`i64`]::checked_add. From the first money column whose fold exceeded `i64`
//! on, the row carries [`crate::domain::result::Cell::Text`] `"overflow"`
//! markers instead of numbers, and once the running balance itself broke, the
//! balance of THAT month and of every later month is a marker too (it can no
//! longer be continued). No row is dropped, no number wraps around, and
//! [`crate::domain::result::money_sum`] on a marked column refuses with
//! `NotMoney` — the signal plan 5.8 logs as a warning.

use super::analyse_categories::belongs_to_year;
use super::view;
use crate::domain::result;
use crate::domain::result::Cell;
use crate::domain::result::Kind;
use crate::domain::result::Table;
use crate::domain::result::add_row;

/// The canonical slug of this analysis: the built-in name the `analyze`
/// command, the `report` document and an analysis plugin all name (planning
/// decision D-C: `cashflow`).
pub const NAME: &str = "cashflow";

/// The marker text an overflowed month row carries in place of a number
/// (planning decision 34, the same convention as
/// [`crate::technical::analyse_categories`] and the same pinned constant text).
const OVERFLOW_MARKER: &str = "overflow";

/// The length of the month key `YYYY-MM` cut from the stored `YYYY-MM-DD`
/// date; the fifth character (`-`) is what [`belongs_to_year`] checks too.
const MONTH_KEY_LEN: usize = 7;

/// The income/expense/net/balance table per month of the store.
///
/// The buckets: an entry of the year (its date passes
/// [`belongs_to_year`]) falls into the month `&date[..7]` of its date. Income
/// is the sum of the positive amounts, expense the sum of the negative ones
/// (kept NEGATIVE), net `income + expense`, `balance` the running total over
/// the filtered months in ascending order — every sum of minor units, exact,
/// never a float (planning decision 11).
///
/// A month with no transaction has NO row (months are not padded), and the
/// running balance only ever covers months the year filter kept. The table
/// name carries the year when one was given, e.g. `"cash flow 2024"`
/// (planning decision 16).
pub fn cash_flow(entries: &[view::Entry], year: Option<i64>) -> result::Table {
    let suffix = match year {
        None => String::new(),
        Some(value) => {
            format!(" {value}")
        }
    };
    let mut table = result::table(
        &format!("cash flow{suffix}"),
        &[
            ("month", Kind::Text),
            ("income", Kind::Money),
            ("expense", Kind::Money),
            ("net", Kind::Money),
            ("balance", Kind::Money),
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
    let mut balance: i64 = 0;
    let mut balance_valid: bool = true;
    for month in months.iter() {
        push_row(
            &mut table,
            &month.key,
            &month.totals,
            &mut balance,
            &mut balance_valid,
        );
    }
    return table;
}

/// The sums of one month, and which folds of it exceeded `i64`.
///
/// An overflowed sum is NOT read, only the marker cells are written; the
/// partial value stays in the field purely so the struct needs no `Option`.
#[derive(Copy, Clone)]
struct Totals {
    income: i64,
    expense: i64,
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
/// negative); a zero amount contributes to neither sum.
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
    }
}

/// Add the row of one month: the month key, income, expense, net, and the
/// running `balance` continued through `balance`/`balance_valid` (the running
/// total over the FILTERED months only, started at 0 by the caller).
///
/// A balance that already broke stays broken: `balance_valid` is what carries
/// the failure into every later month, whose balance cell is a marker too.
///
/// When any fold of this row exceeded `i64`, the row enters through
/// `table.rows` DIRECTLY, because [`add_row`] would reject a marker cell in a
/// money column (planning decision 34 — the pinned convention also used by
/// [`crate::technical::analyse_categories`]): from the first overflowed money
/// column on, the money cells carry [`OVERFLOW_MARKER`]; cells before it keep
/// their exact numbers. No row is dropped and no number is wrapped.
fn push_row(
    table: &mut Table,
    key: &str,
    totals: &Totals,
    balance: &mut i64,
    balance_valid: &mut bool,
) {
    let mut net_overflowed = totals.income_overflowed || totals.expense_overflowed;
    let net = match totals.income.checked_add(totals.expense) {
        Some(net) => net,
        None => {
            net_overflowed = true;
            0
        }
    };
    let mut balance_overflowed: bool = !*balance_valid;
    if net_overflowed {
        // The net of this month is not a number, so it cannot be added to a
        // running total that is: the balance breaks here and from here on.
        balance_overflowed = true;
        *balance_valid = false;
    } else if *balance_valid {
        match balance.checked_add(net) {
            Some(sum) => {
                *balance = sum;
            }
            None => {
                balance_overflowed = true;
                *balance_valid = false;
            }
        }
    }
    // `net_overflowed` is already set by a broken income or expense fold, so
    // these two flags cover every broken fold of the row.
    if !net_overflowed && !balance_overflowed {
        let row = vec![
            Cell::Text(key.to_string()),
            Cell::Money(totals.income),
            Cell::Money(totals.expense),
            Cell::Money(net),
            Cell::Money(*balance),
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
    // The first money column whose fold broke starts the marker run; the
    // cells before it keep their exact numbers, which is why the row cannot
    // pass through `add_row` and goes through the public `rows` field instead
    // (decision 34). `money_sum` on the column then refuses with `NotMoney` —
    // the exact signal plan 5.8 logs as a warning.
    let marker_from: usize = if totals.income_overflowed {
        1
    } else if totals.expense_overflowed {
        2
    } else if net_overflowed {
        3
    } else {
        4
    };
    let cells: Vec<Cell> = vec![
        Cell::Text(key.to_string()),
        marker_or_money(1, marker_from, totals.income),
        marker_or_money(2, marker_from, totals.expense),
        marker_or_money(3, marker_from, net),
        marker_or_money(4, marker_from, *balance),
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
// copied HERE (the consts of `view.rs` and of `analyse_categories.rs` are
// `#[cfg(test)]`-private to their modules and cannot be reused), verbatim from
// `testdata/`.
// ============================================================================

/// The SCRATCH PARENT of THIS module, module-private like every other module's
/// (`test-scratch-view`, `test-scratch-analyse-categories`, …), so no other
/// module's cleanup can ever delete this test's scratch tree.
#[cfg(test)]
const SCRATCH_PARENT: &str = "test-scratch-analyse-cashflow";

/// The scratch ROOT of one test PROCESS: `test-scratch-analyse-cashflow
/// /p<process id>`. The module-private parent alone is NOT collision-proof:
/// `cargo test` runs the test binary with the PACKAGE directory as its
/// working directory, so TWO concurrent `cargo test` runs of this workspace
/// (GitHub issue #11) read and write the SAME scratch store; the PROCESS ID
/// segment is what no other run can name. It sits BELOW the module's own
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
        "cannot create the analyse cashflow test scratch directory after {SCRATCH_CREATE_ATTEMPTS} attempts: {}",
        dir.display()
    );
}

/// A scratch store below `test-scratch-analyse-cashflow/p<pid>/<name>`; the
/// test removes it with [`remove_scratch`] before it finishes.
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

/// The verbatim text of `testdata/rules/sample.rules`. Cash flow never reads
/// it; it is here so the fixture store is the SAME store as T2's, proving the
/// analysis ignores it.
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

/// The verbatim text of `testdata/categories.csv`. Cash flow never reads it —
/// not one of its rows comes from the category tree — it is the fixture
/// store's proof of that.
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
/// side files as T2's fixture store; cash flow reads only the transactions.
#[cfg(test)]
fn fill_fixture_store(store: &std::path::PathBuf) {
    write_file(store, "transactions.csv", FIXTURE_TRANSACTIONS_TEXT);
    write_file(store, "rules/10-built-in.rules", FIXTURE_SAMPLE_RULES_TEXT);
    write_file(store, "categories.csv", FIXTURE_CATEGORIES_TEXT);
}

/// The rows of a table as `(month, income, expense, net, balance)`, the five
/// pinned cells of every row of this analysis. Money cells are read as the
/// minor units the table holds; a marker row fails the test rather than being
/// silently read as a number.
#[cfg(test)]
fn rows_of(table: &Table) -> Vec<(String, i64, i64, i64, i64)> {
    let mut found = Vec::<(String, i64, i64, i64, i64)>::new();
    for row in table.rows.iter() {
        if row.len() != 5 {
            panic!("A TEST TABLE ROW MUST HOLD FIVE CELLS: {row:?}");
        }
        let month = row_text(&row[0]);
        let income = money_cell(1, &row[1]);
        let expense = money_cell(2, &row[2]);
        let net = money_cell(3, &row[3]);
        let balance = money_cell(4, &row[4]);
        found.push((month, income, expense, net, balance));
    }
    return found;
}

/// The text of a month cell, with the shape checked.
#[cfg(test)]
fn row_text(cell: &Cell) -> String {
    return match cell {
        Cell::Text(text) => text.to_string(),
        other => {
            panic!("THE MONTH CELL MUST BE TEXT: {other:?}")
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

/// Hand-computed rows of the fixture store WITHOUT a year (decision D-I, the
/// numbers are pinned by the plan and derived by hand, never read back): 22
/// transactions, every date in 2024, four months.
/// `2024-01`: income 42000; expense -3999-5990-1847-123456-12990 = -148282;
/// net -106282; balance -106282.
/// `2024-02`: income 85000; expense -8990-2500-3456 = -14946; net 70054;
/// balance -106282+70054 = -36228.
/// `2024-03`: income 0; expense -1590-1500-1500-6789 = -11379 (the duplicate
/// `80c63211a8#2` row is its own transaction); net -11379; balance
/// -36228-11379 = -47607.
/// `2024-04`: income 2599+899+12000+3450 = 18948; expense -1999-4500-799-2999
/// = -10297; net 8651; balance -47607+8651 = -38956.
/// The four nets add up: -106282+70054-11379+8651 = -38956, the fixture's
/// total (the same hand-added 22 rows as T2's test).
#[cfg(test)]
fn expected_fixture_rows() -> Vec<(String, i64, i64, i64, i64)> {
    return vec![
        ("2024-01".to_string(), 42000, -148282, -106282, -106282),
        ("2024-02".to_string(), 85000, -14946, 70054, -36228),
        ("2024-03".to_string(), 0, -11379, -11379, -47607),
        ("2024-04".to_string(), 18948, -10297, 8651, -38956),
    ];
}

#[test]
fn fixture_store_cash_flow_months_and_balances() {
    let store = make_store("analyse-cashflow-fixture");
    fill_fixture_store(&store);
    let view = view::read_view(&store);
    let table = cash_flow(&view.entries, None);
    // Display name: no year, so no suffix (decision 16).
    assert!(table.name == "cash flow");
    assert!(
        result::header(&table)
            == vec![
                "month".to_string(),
                "income".to_string(),
                "expense".to_string(),
                "net".to_string(),
                "balance".to_string(),
            ]
    );
    // The four months of the fixture, ascending, none padded.
    assert!(table.rows.len() == 4);
    assert_eq!(rows_of(&table), expected_fixture_rows());
    // Plan 5.3: the sum of income minus expenses equals the final balance.
    let last = &table.rows[table.rows.len() - 1];
    assert!(money_cell(4, &last[4]) == -38956);
    remove_scratch(store);
}

#[test]
fn income_minuses_expenses_equals_final_balance() {
    let store = make_store("analyse-cashflow-identity");
    fill_fixture_store(&store);
    let view = view::read_view(&store);
    let table = cash_flow(&view.entries, None);
    // Hand-computed over the four rows: income 42000+85000+0+18948 = 145948,
    // expense -148282-14946-11379-10297 = -184904. The expense column is kept
    // NEGATIVE (pinned by the test 1 rows), so plan 5.3's identity "sum of
    // income minus expenses equals final balance" is the sum of the two money
    // columns as they stand: 145948 + (-184904) = -38956.
    assert_eq!(result::money_sum(&table, 1), Ok(145948));
    assert_eq!(result::money_sum(&table, 2), Ok(-184904));
    let net = result::money_sum(&table, 1).unwrap() + result::money_sum(&table, 2).unwrap();
    let last = &table.rows[table.rows.len() - 1];
    assert_eq!(net, money_cell(4, &last[4]));
    remove_scratch(store);
}

#[test]
fn negative_balance_is_not_clamped() {
    let store = make_store("analyse-cashflow-negative");
    write_file(
        &store,
        "transactions.csv",
        "# columns: id;date;amount;currency;description;counterparty;source\n1111aaaabbbb;2024-01-15;-5000;EUR;TEST MERCHANT;TEST;test.pdf\n",
    );
    let view = view::read_view(&store);
    let table = cash_flow(&view.entries, None);
    // The balance goes negative and stays negative: written as-is, not
    // clamped to 0, and the month is NOT dropped for being negative.
    assert_eq!(
        rows_of(&table),
        vec![("2024-01".to_string(), 0, -5000, -5000, -5000)]
    );
    remove_scratch(store);
}

#[test]
fn months_are_ascending_across_a_year_boundary() {
    let store = make_store("analyse-cashflow-boundary");
    write_file(
        &store,
        "transactions.csv",
        "# columns: id;date;amount;currency;description;counterparty;source\n2222aaaacccc;2024-01-05;2500;EUR;TEST INCOME;TEST;test.pdf\n3332aaaadddd;2023-12-20;-1000;EUR;TEST OUTGOING;TEST;test.pdf\n",
    );
    let view = view::read_view(&store);
    // The rows enter the file OUT OF ORDER on purpose: the table must sort
    // them ascending across the year boundary, and the balance must run from
    // 2023-12 into 2024-01.
    let table = cash_flow(&view.entries, None);
    assert_eq!(
        rows_of(&table),
        vec![
            ("2023-12".to_string(), 0, -1000, -1000, -1000),
            ("2024-01".to_string(), 2500, 0, 2500, 1500),
        ]
    );
    remove_scratch(store);
}

#[test]
fn year_filter_starts_the_balance_at_the_first_month_of_that_year() {
    let store = make_store("analyse-cashflow-year");
    write_file(
        &store,
        "transactions.csv",
        "# columns: id;date;amount;currency;description;counterparty;source\n2222aaaacccc;2024-01-05;2500;EUR;TEST INCOME;TEST;test.pdf\n3332aaaadddd;2023-12-20;-1000;EUR;TEST OUTGOING;TEST;test.pdf\n",
    );
    let view = view::read_view(&store);
    let table = cash_flow(&view.entries, Some(2024));
    // The 2023 row is ignored ENTIRELY, not folded into the balance: the
    // running total starts at 0 in the first 2024 month.
    assert_eq!(
        rows_of(&table),
        vec![("2024-01".to_string(), 2500, 0, 2500, 2500)]
    );
    remove_scratch(store);
}

#[test]
fn empty_month_is_not_synthesised() {
    let store = make_store("analyse-cashflow-no-padding");
    write_file(
        &store,
        "transactions.csv",
        "# columns: id;date;amount;currency;description;counterparty;source\n4443aaaaeeee;2024-03-10;-700;EUR;TEST MERCHANT;TEST;test.pdf\n",
    );
    let view = view::read_view(&store);
    let table = cash_flow(&view.entries, None);
    // A store with only March shows ONE row, not a January and a February of
    // zeros before it.
    assert!(table.rows.len() == 1);
    assert_eq!(
        rows_of(&table),
        vec![("2024-03".to_string(), 0, -700, -700, -700)]
    );
    remove_scratch(store);
}

#[test]
fn cash_flow_name_and_columns_are_pinned() {
    // The canonical slug (decision D-C) and the display-name rule (decision
    // 16): "<base name>< year>" with a leading space, empty base suffix when
    // no year. No store is needed: the name and header are set before any row.
    assert_eq!(NAME, "cashflow");
    let named = cash_flow(&[], Some(2024));
    assert!(named.name == "cash flow 2024");
    assert_eq!(
        result::header(&named),
        vec![
            "month".to_string(),
            "income".to_string(),
            "expense".to_string(),
            "net".to_string(),
            "balance".to_string(),
        ]
    );
    assert!(result::is_empty(&named));
}
