// ============================================================================
// Plan 2026-12-26 T1 — THE GRAPH FOUNDATION, HEADLESS (no window toolkit, no
// I/O): gui/src/graph.rs is the wire-table → graph data layer T2/T3 consume.
//
// The five fixtures below are the contract-pinned catalogs (01_research.md G;
// the column names/types of core/src/technical/analyse_*.rs and
// plugins/analysis-rust/src/main.rs), incl. the exact
// `"average expense (truncated)"` column name and the plugin's
// `["month","count"]`. The tests pin: exact-shape matching (and "unknown →
// no graph"), the per-cell money-only overflow skip, count cells never
// skipped, row-order preservation, the grouped-bar argument math, the
// dual-axis scale round trip (D3=A), and the money-text delegation to the
// canonical printer (D2=C).
// ============================================================================

use gui::graph::AxisKind;
use gui::graph::GraphKind;
use gui::graph::dual_axis_scale;
use gui::graph::graph_spec_for;
use gui::graph::grouped_bar_argument;
use gui::graph::join_cells_typed;
use gui::graph::mode_labels;
use gui::graph::money_text;
use gui::graph::money_text_with_currency;
use gui::graph::plot_id;
use gui::graph::scale_count;
use gui::graph::tables_cap;
use gui::graph::truncate_label;
use gui::graph::unscale_count;
use serde_json::Value;
use serde_json::json;

// ----------------------------------------------------------------------------
// The five wire-table fixtures — the exact catalogs, with the doc's own
// example rows where they exist (biggest-spendings: the pinned
// `core-event-result-analyze` example; cashflow/monthly-stats/categories:
// the analyses' fixture rows).
// ----------------------------------------------------------------------------

fn categories_table() -> Value {
    return json!({
        "name": "income and expenses by category 2024",
        "columns": ["category", "income", "expense", "net"],
        "column_types": ["text", "money", "money", "money"],
        "rows": [
            ["food", 0, -40015, -40015],
            ["finance", 139000, -5499, 133501]
        ]
    });
}

fn cashflow_table() -> Value {
    return json!({
        "name": "cash flow 2024",
        "columns": ["month", "income", "expense", "net", "balance"],
        "column_types": ["text", "money", "money", "money", "money"],
        "rows": [["2024-01", 2500, 0, 2500, 2500]]
    });
}

fn monthly_stats_table() -> Value {
    return json!({
        "name": "monthly statistics 2024",
        "columns": ["month", "transactions", "income", "expense", "average expense (truncated)"],
        "column_types": ["text", "count", "money", "money", "money"],
        "rows": [["2024-01", 6, 42000, -148282, -29656]]
    });
}

fn biggest_spendings_table() -> Value {
    return json!({
        "name": "biggest spendings 2024",
        "columns": ["date", "description", "amount"],
        "column_types": ["date", "text", "money"],
        "rows": [
            ["2024-01-24", "MEGA MART 04", -123456],
            ["2024-02-01", "OTHER MARKET", -5000]
        ]
    });
}

fn expense_count_table() -> Value {
    return json!({
        "name": "expense count 2024",
        "columns": ["month", "count"],
        "column_types": ["text", "count"],
        "rows": [["2024-01", 2], ["2024-02", 1]]
    });
}

// ----------------------------------------------------------------------------
// (a) Shape matching — each of the five exact catalogs yields the right
// GraphKind + series count + correct axes.
// ----------------------------------------------------------------------------

#[test]
fn the_five_exact_catalogs_match() {
    let spec = graph_spec_for(&categories_table()).expect("the categories shape must match");
    assert_eq!(spec.kind, GraphKind::Categories);
    assert_eq!(spec.x_label, "category");
    assert_eq!(
        spec.x_labels,
        vec!["food".to_string(), "finance".to_string()]
    );
    assert_eq!(spec.axes, vec![AxisKind::Money]);
    assert_eq!(spec.series.len(), 3);
    assert_eq!(spec.series[0].name, "income");
    assert_eq!(spec.series[1].name, "expense");
    assert_eq!(spec.series[2].name, "net");
    assert_eq!(spec.series[0].values, vec![Some(0.0), Some(139000.0)]);
    assert_eq!(spec.series[1].values, vec![Some(-40015.0), Some(-5499.0)]);
    assert_eq!(spec.series[2].values, vec![Some(-40015.0), Some(133501.0)]);

    let spec = graph_spec_for(&cashflow_table()).expect("the cashflow shape must match");
    assert_eq!(spec.kind, GraphKind::Cashflow);
    assert_eq!(spec.x_label, "month");
    assert_eq!(spec.x_labels, vec!["2024-01".to_string()]);
    assert_eq!(spec.axes, vec![AxisKind::Money]);
    assert_eq!(spec.series.len(), 4);
    assert_eq!(spec.series[0].name, "income");
    assert_eq!(spec.series[1].name, "expense");
    assert_eq!(spec.series[2].name, "net");
    assert_eq!(spec.series[3].name, "balance");
    assert_eq!(spec.series[0].values, vec![Some(2500.0)]);
    assert_eq!(spec.series[1].values, vec![Some(0.0)]);
    assert_eq!(spec.series[2].values, vec![Some(2500.0)]);
    assert_eq!(spec.series[3].values, vec![Some(2500.0)]);

    let spec = graph_spec_for(&monthly_stats_table()).expect("the monthly-stats shape must match");
    assert_eq!(spec.kind, GraphKind::MonthlyStats);
    assert_eq!(spec.x_label, "month");
    assert_eq!(spec.axes, vec![AxisKind::Money, AxisKind::Count]);
    assert_eq!(spec.series.len(), 4);
    assert_eq!(spec.series[0].name, "transactions");
    assert_eq!(spec.series[1].name, "income");
    assert_eq!(spec.series[2].name, "expense");
    assert_eq!(spec.series[3].name, "average expense (truncated)");
    assert_eq!(spec.series[0].values, vec![Some(6.0)]);
    assert_eq!(spec.series[1].values, vec![Some(42000.0)]);
    assert_eq!(spec.series[2].values, vec![Some(-148282.0)]);
    assert_eq!(spec.series[3].values, vec![Some(-29656.0)]);

    let spec =
        graph_spec_for(&biggest_spendings_table()).expect("the biggest-spendings shape must match");
    assert_eq!(spec.kind, GraphKind::BiggestSpendings);
    assert_eq!(spec.x_label, "description");
    assert_eq!(spec.axes, vec![AxisKind::Money]);
    assert_eq!(spec.series.len(), 1);
    assert_eq!(spec.series[0].name, "amount");
    assert_eq!(spec.series[0].values, vec![Some(-123456.0), Some(-5000.0)]);

    let spec = graph_spec_for(&expense_count_table()).expect("the expense-count shape must match");
    assert_eq!(spec.kind, GraphKind::ExpenseCount);
    assert_eq!(spec.x_label, "month");
    assert_eq!(spec.axes, vec![AxisKind::Count]);
    assert_eq!(spec.series.len(), 1);
    assert_eq!(spec.series[0].name, "count");
    assert_eq!(spec.series[0].values, vec![Some(2.0), Some(1.0)]);
}

// ----------------------------------------------------------------------------
// (b) Unknown shapes get no graph.
// ----------------------------------------------------------------------------

#[test]
fn unknown_shapes_get_no_graph() {
    let unknown = json!({
        "name": "something else",
        "columns": ["foo", "bar"],
        "column_types": ["text", "text"],
        "rows": [["a", 1]]
    });
    assert!(graph_spec_for(&unknown).is_none());

    // A missing `column_types` key: no graph.
    let no_types = json!({
        "name": "cash flow 2024",
        "columns": ["month", "income", "expense", "net", "balance"],
        "rows": [["2024-01", 2500, 0, 2500, 2500]]
    });
    assert!(graph_spec_for(&no_types).is_none());

    // A wrong array length (one type short of the cashflow catalog): no graph.
    let short_types = json!({
        "columns": ["month", "income", "expense", "net", "balance"],
        "column_types": ["text", "money", "money", "money"],
        "rows": []
    });
    assert!(graph_spec_for(&short_types).is_none());

    // One differing type (the cashflow `month` typed date): no graph.
    let wrong_type = json!({
        "columns": ["month", "income", "expense", "net", "balance"],
        "column_types": ["date", "money", "money", "money", "money"],
        "rows": []
    });
    assert!(graph_spec_for(&wrong_type).is_none());

    // Duplicate column names never match a known catalog (the match requires
    // the EXACT column list).
    let duplicated = json!({
        "columns": ["month", "month"],
        "column_types": ["text", "count"],
        "rows": [["2024-01", 2]]
    });
    assert!(graph_spec_for(&duplicated).is_none());
}

// ----------------------------------------------------------------------------
// (c) The overflow skip is per-cell and money-only.
// ----------------------------------------------------------------------------

#[test]
fn overflow_cells_are_skipped_per_cell() {
    let table = json!({
        "columns": ["month", "income", "expense", "net", "balance"],
        "column_types": ["text", "money", "money", "money", "money"],
        "rows": [["2024-01", "overflow", -150000, 50000, 50000]]
    });
    let spec = graph_spec_for(&table).expect("the cashflow shape must match");
    assert_eq!(spec.series[0].name, "income");
    assert_eq!(spec.series[0].values, vec![None]);
    assert_eq!(spec.series[1].values, vec![Some(-150000.0)]);
    assert_eq!(spec.series[2].values, vec![Some(50000.0)]);
    assert_eq!(spec.series[3].values, vec![Some(50000.0)]);
    // The row itself is kept — its label and its other cells still plot.
    assert_eq!(spec.x_labels, vec!["2024-01".to_string()]);
}

// ----------------------------------------------------------------------------
// (d) Count cells are never skipped.
// ----------------------------------------------------------------------------

#[test]
fn count_cells_are_never_skipped() {
    let spec = graph_spec_for(&monthly_stats_table()).expect("the monthly-stats shape must match");
    let transactions = &spec.series[0];
    assert_eq!(transactions.name, "transactions");
    assert_eq!(transactions.values, vec![Some(6.0)]);
}

// ----------------------------------------------------------------------------
// (e) Row-order preservation — biggest-spendings x_labels follow the rows
// array order verbatim (the table is already sorted largest |amount| first;
// the graph must NOT re-sort).
// ----------------------------------------------------------------------------

#[test]
fn x_labels_follow_the_row_order() {
    let spec =
        graph_spec_for(&biggest_spendings_table()).expect("the biggest-spendings shape must match");
    assert_eq!(
        spec.x_labels,
        vec!["MEGA MART 04".to_string(), "OTHER MARKET".to_string()]
    );
    assert_eq!(spec.series[0].values, vec![Some(-123456.0), Some(-5000.0)]);
}

// ----------------------------------------------------------------------------
// (f) grouped_bar_argument — count=3, width=0.2, gap=0.0, slot=5.0 centers
// the three bars on 4.8, 5.0, 5.2.
// ----------------------------------------------------------------------------

#[test]
fn grouped_bars_center_on_their_slot() {
    let first = grouped_bar_argument(5.0, 0, 3, 0.2, 0.0);
    let middle = grouped_bar_argument(5.0, 1, 3, 0.2, 0.0);
    let last = grouped_bar_argument(5.0, 2, 3, 0.2, 0.0);
    assert!((first - 4.8).abs() < 1e-9, "first bar: {first}");
    assert!((middle - 5.0).abs() < 1e-9, "middle bar: {middle}");
    assert!((last - 5.2).abs() < 1e-9, "last bar: {last}");
}

// ----------------------------------------------------------------------------
// (g) The dual-axis scale (D3=A) — factor = money_max_abs / max(count_max,
// 1.0); scale/unscale round-trip; a zero money range plots counts unscaled.
// ----------------------------------------------------------------------------

#[test]
fn dual_axis_scale_round_trips_counts() {
    let scale = dual_axis_scale(1_000_000.0, 10.0);
    assert_eq!(scale.factor, 100_000.0);
    let scaled = scale_count(7.0, &scale);
    assert!((scaled - 700_000.0).abs() < 1e-9, "scaled: {scaled}");
    let back = unscale_count(scaled, &scale);
    assert!((back - 7.0).abs() < 1e-9, "round trip: {back}");

    // A table whose money values are all zero: factor 0.0, counts plot
    // unscaled (the helpers are then the identity).
    let zero = dual_axis_scale(0.0, 10.0);
    assert_eq!(zero.factor, 0.0);
    assert_eq!(scale_count(7.0, &zero), 7.0);
    assert_eq!(unscale_count(7.0, &zero), 7.0);
}

// ----------------------------------------------------------------------------
// (h) money_text — the delegation identity with the canonical printer, and
// the research-verified golden (`print_with_currency_renders_the_default_unit`
// in core/src/domain/money.rs).
// ----------------------------------------------------------------------------

#[test]
fn money_text_delegates_to_the_canonical_printer() {
    for amount in [-123456i64, -1, 0, 5, 123456, 100_000_000] {
        assert_eq!(
            money_text(amount),
            core::domain::money::print_with_currency(amount, "EUR")
        );
    }
    assert_eq!(money_text(-123456), "-1.234,56 €");
}

#[test]
fn money_text_with_currency_pins_the_unit_forms() {
    assert_eq!(money_text_with_currency(-123456, "EUR"), "-1.234,56 €");
    assert_eq!(money_text_with_currency(-123456, ""), "-1.234,56 €");
    assert_eq!(money_text_with_currency(250, "USD"), "2,50 USD");
    assert_eq!(money_text_with_currency(-123456, "USD"), "-1.234,56 USD");
    assert_eq!(money_text_with_currency(1234567, "USD"), "12.345,67 USD");
}

// ----------------------------------------------------------------------------
// T5 — the typed row joiner of the analyze tables' plain rows: money-typed
// columns render the canonical money text (the DEFAULT ` €` — the wire
// carries no per-row currency; Q5), the `"overflow"` marker passes through
// BARE, non-money columns keep raw digits, and non-array input renders
// empty (the untyped joiner's behavior, unchanged).
// ----------------------------------------------------------------------------

#[test]
fn join_cells_typed_formats_money_columns_only() {
    let types = vec!["text".to_string(), "money".to_string(), "text".to_string()];
    let row = json!(["a1", -123456i64, "EUR"]);
    assert_eq!(join_cells_typed(&row, &types), "a1 | -1.234,56 € | EUR");
    // overflow marker passes through unchanged (string cell in a money column)
    let row2 = json!(["a2", "overflow", "USD"]);
    assert_eq!(join_cells_typed(&row2, &types), "a2 | overflow | USD");
    // non-money integer columns keep raw digits
    let types_count = vec!["text".to_string(), "count".to_string()];
    let row3 = json!(["b", 7i64]);
    assert_eq!(join_cells_typed(&row3, &types_count), "b | 7");
    // non-array input -> empty string (unchanged behavior)
    assert_eq!(join_cells_typed(&json!({"x": 1}), &types), "");
}

// ----------------------------------------------------------------------------
// The defensive edge cases of the brief: rows with the wrong cell count are
// skipped entirely (labels and values stay aligned), empty rows yield empty
// labels/values, and non-integer numbers in money cells are skipped.
// ----------------------------------------------------------------------------

#[test]
fn defensive_row_and_cell_rules() {
    let table = json!({
        "columns": ["month", "count"],
        "column_types": ["text", "count"],
        "rows": [
            ["2024-01", 2],
            ["2024-02"],
            ["2024-03", 1]
        ]
    });
    let spec = graph_spec_for(&table).expect("the expense-count shape must match");
    assert_eq!(
        spec.x_labels,
        vec!["2024-01".to_string(), "2024-03".to_string()]
    );
    assert_eq!(spec.series[0].values, vec![Some(2.0), Some(1.0)]);

    let empty = json!({
        "columns": ["month", "count"],
        "column_types": ["text", "count"],
        "rows": []
    });
    let spec = graph_spec_for(&empty).expect("the expense-count shape must match");
    assert!(spec.x_labels.is_empty());
    assert!(spec.series[0].values.is_empty());

    let fractional = json!({
        "columns": ["month", "income", "expense", "net", "balance"],
        "column_types": ["text", "money", "money", "money", "money"],
        "rows": [["2024-01", 1.5, -100, 50, 50]]
    });
    let spec = graph_spec_for(&fractional).expect("the cashflow shape must match");
    assert_eq!(spec.series[0].values, vec![None]);
    assert_eq!(spec.series[1].values, vec![Some(-100.0)]);
}

// ----------------------------------------------------------------------------
// (i) T2 guard — `draw_graph` is unreachable headless (it needs a window), so
// this test guards the two headless-reachable surfaces T2 adds or relies on:
// the mode labels of ALL FIVE kinds (the exact pairs of the T2 brief), and
// the cashflow wire table in the documented table shape (name/columns/
// column_types/rows — core-protocol.md) yielding `GraphKind::Cashflow` with
// its four series named income/expense/net/balance in wire column order.
// ----------------------------------------------------------------------------

#[test]
fn t2_guard_mode_labels_and_cashflow_spec() {
    assert_eq!(
        mode_labels(GraphKind::Categories),
        ("line graph", "bar graph")
    );
    assert_eq!(
        mode_labels(GraphKind::Cashflow),
        ("line graph", "bar graph")
    );
    assert_eq!(
        mode_labels(GraphKind::MonthlyStats),
        ("line graph", "bar graph")
    );
    assert_eq!(
        mode_labels(GraphKind::BiggestSpendings),
        ("horizontal bars", "vertical bars")
    );
    assert_eq!(
        mode_labels(GraphKind::ExpenseCount),
        ("line graph", "bar graph")
    );

    let spec = graph_spec_for(&cashflow_table()).expect("the cashflow shape must match");
    assert_eq!(spec.kind, GraphKind::Cashflow);
    let names: Vec<&str> = spec
        .series
        .iter()
        .map(|series| series.name.as_str())
        .collect();
    assert_eq!(names, vec!["income", "expense", "net", "balance"]);
}

// ----------------------------------------------------------------------------
// (j) T3 guard — the spec facts the four new rendering arms consume: the
// monthly-stats 4-series + dual-axis spec (a), the dual-axis scale on THIS
// table's fixture numbers with the exact round trip (b), the biggest-spendings
// pinned doc-example row (c) incl. its `date_labels` (C3), and the
// expense-count count axis (d). The `draw_graph` arms themselves stay
// unreachable headless (they need a window) — their rendering is verified
// visually at T5 acceptance.
// ----------------------------------------------------------------------------

#[test]
fn t3_guard_specs_of_the_four_new_kinds() {
    // (a) monthly-stats: the fixture row ("2024-01", 6, 42000, -148282,
    // -29656) yields 4 series with the exact column names — including
    // "average expense (truncated)" — and the dual axes [Money, Count].
    let spec = graph_spec_for(&monthly_stats_table()).expect("the monthly-stats shape must match");
    assert_eq!(spec.kind, GraphKind::MonthlyStats);
    let names: Vec<&str> = spec
        .series
        .iter()
        .map(|series| series.name.as_str())
        .collect();
    assert_eq!(
        names,
        vec![
            "transactions",
            "income",
            "expense",
            "average expense (truncated)"
        ]
    );
    assert_eq!(spec.axes, vec![AxisKind::Money, AxisKind::Count]);
    assert_eq!(spec.series[0].values, vec![Some(6.0)]);
    assert_eq!(spec.series[1].values, vec![Some(42000.0)]);
    assert_eq!(spec.series[2].values, vec![Some(-148282.0)]);
    assert_eq!(spec.series[3].values, vec![Some(-29656.0)]);

    // (b) the dual-axis scale (D3=A) on THIS table's numbers: the factor is
    // 148282.0 / 6.0, and the scale/unscale round trip is the identity — the
    // right-axis formatter inverts the EXACT factor the count series was
    // pre-scaled with.
    let scale = dual_axis_scale(148282.0, 6.0);
    assert_eq!(scale.factor, 148282.0 / 6.0);
    let scaled = scale_count(6.0, &scale);
    assert!((scaled - 148282.0).abs() < 1e-9, "scaled: {scaled}");
    let back = unscale_count(scaled, &scale);
    assert!((back - 6.0).abs() < 1e-9, "round trip: {back}");

    // (c) biggest-spendings: the pinned doc example row — x_labels are the
    // descriptions in row order, the single series is the amount, money axis.
    let pinned = json!({
        "name": "biggest spendings 2024",
        "columns": ["date", "description", "amount"],
        "column_types": ["date", "text", "money"],
        "rows": [["2024-01-24", "MEGA MART 04", -123456]]
    });
    let spec = graph_spec_for(&pinned).expect("the biggest-spendings shape must match");
    assert_eq!(spec.kind, GraphKind::BiggestSpendings);
    assert_eq!(spec.x_labels, vec!["MEGA MART 04".to_string()]);
    assert_eq!(spec.series[0].name, "amount");
    assert_eq!(spec.series[0].values, vec![Some(-123456.0)]);
    assert_eq!(spec.axes, vec![AxisKind::Money]);

    // C3: the date column feeds `date_labels` — the pinned example's date,
    // and the 2-row fixture's dates in row order, aligned 1:1 with the kept
    // rows — and it is EMPTY for every other kind.
    assert_eq!(spec.date_labels, vec!["2024-01-24".to_string()]);
    let spec =
        graph_spec_for(&biggest_spendings_table()).expect("the biggest-spendings shape must match");
    assert_eq!(
        spec.date_labels,
        vec!["2024-01-24".to_string(), "2024-02-01".to_string()]
    );
    let cashflow = graph_spec_for(&cashflow_table()).expect("the cashflow shape must match");
    assert!(cashflow.date_labels.is_empty());
    let monthly =
        graph_spec_for(&monthly_stats_table()).expect("the monthly-stats shape must match");
    assert!(monthly.date_labels.is_empty());
    let categories = graph_spec_for(&categories_table()).expect("the categories shape must match");
    assert!(categories.date_labels.is_empty());
    let expense_count =
        graph_spec_for(&expense_count_table()).expect("the expense-count shape must match");
    assert!(expense_count.date_labels.is_empty());

    // (d) expense-count: the pure count axis, one series named "count".
    let spec = graph_spec_for(&expense_count_table()).expect("the expense-count shape must match");
    assert_eq!(spec.kind, GraphKind::ExpenseCount);
    assert_eq!(spec.axes, vec![AxisKind::Count]);
    assert_eq!(spec.series.len(), 1);
    assert_eq!(spec.series[0].name, "count");
    assert_eq!(spec.series[0].values, vec![Some(2.0), Some(1.0)]);
}

// ----------------------------------------------------------------------------
// (k) T6 guard — the plot-id construction (user item 4): the id carries BOTH
// the table position AND the kind's Debug name, so switching to a different
// analysis (a different kind) yields a DIFFERENT plot id — egui_plot stores
// each plot's transform in its egui memory keyed by the plot id, so the new
// analysis starts from the default framing instead of inheriting the previous
// analysis's (possibly empty-looking) view. The position alone still
// disambiguates same-kind tables at different positions; the mode toggle
// keeps the same id (plot_id takes NO `toggled` argument — same table, same
// kind, same id — so the view persists across line ↔ bar within a table,
// the intended behavior).
// ----------------------------------------------------------------------------

#[test]
fn t6_guard_plot_id_carries_position_and_kind() {
    // The exact construction: position + the kind's Debug name.
    assert_eq!(plot_id(0, GraphKind::Cashflow), "graph-0-Cashflow");
    assert_eq!(
        plot_id(3, GraphKind::BiggestSpendings),
        "graph-3-BiggestSpendings"
    );

    // The five kinds are pairwise distinct at the SAME position — the
    // fresh-memory rule behind "switching an analysis resets the view".
    let kinds = [
        GraphKind::Categories,
        GraphKind::Cashflow,
        GraphKind::MonthlyStats,
        GraphKind::BiggestSpendings,
        GraphKind::ExpenseCount,
    ];
    for (at, kind) in kinds.iter().enumerate() {
        for other in kinds.iter().skip(at + 1) {
            assert_ne!(plot_id(0, *kind), plot_id(0, *other));
        }
    }

    // Same kind at DIFFERENT positions stays disambiguated by the index.
    assert_ne!(
        plot_id(0, GraphKind::Cashflow),
        plot_id(1, GraphKind::Cashflow)
    );
}

// ----------------------------------------------------------------------------
// (l) T7 guard — the truncation helper of the VERTICAL variant's x-axis tick
// labels: UTF-8 multi-byte safety (the truncation counts and takes CHARS,
// never bytes), the no-op for labels that already fit, and the ellipsis
// appended ONLY when the label is actually truncated. The helper is the
// axis-label rendering concern only — `GraphSpec.x_labels` and the bar hover
// keep the FULL descriptions.
// ----------------------------------------------------------------------------

#[test]
fn t7_guard_truncate_label_is_utf8_safe_and_ellipsis_only_when_truncated() {
    // The no-op: a label of at most `max_chars` chars comes back VERBATIM —
    // no ellipsis, also at exactly `max_chars` chars and for the empty label.
    assert_eq!(truncate_label("MEGA MART 04", 12), "MEGA MART 04");
    assert_eq!(truncate_label("MEGA MART 04", 20), "MEGA MART 04");
    assert_eq!(truncate_label("abcd", 4), "abcd");
    assert_eq!(truncate_label("", 4), "");

    // The truncation: the first `max_chars` chars + "…" — the ellipsis is
    // appended ONLY when actually truncated.
    assert_eq!(truncate_label("MEGA MART 04", 4), "MEGA…");
    assert_eq!(truncate_label("TAXI AIRPORT; NIGHT", 4), "TAXI…");
    assert_eq!(truncate_label("MEGA MART 04", 0), "…");

    // UTF-8 multi-byte safety: multi-byte chars count as ONE char each —
    // the truncation is by CHAR count, never by bytes. (A byte-slicing
    // implementation would cut mid-char here: "ü" is 2 bytes.)
    let multi_byte = "üüüüüü"; // 6 chars, 12 bytes
    assert_eq!(multi_byte.chars().count(), 6);
    assert_eq!(multi_byte.len(), 12);
    assert_eq!(truncate_label(multi_byte, 3), "üüü…");
    assert_eq!(truncate_label(multi_byte, 6), "üüüüüü");
    // Mixed multi-byte + ASCII text truncates at the char boundary.
    assert_eq!(truncate_label("nöro", 3), "nör…");
    assert_eq!(truncate_label("nöro", 4), "nöro");
}

// ----------------------------------------------------------------------------
// (m) T1 (issue #34) — the tables block's height cap: the PURE formula
// behind the cap (D1/D5 — egui-free, so unit-testable headlessly): the cap
// DEPENDS on the available (window) height (the 0.35 factor) and never
// drops below the 120 px floor (a tiny window must not yield a zero or
// negative cap).
// ----------------------------------------------------------------------------

#[test]
fn tables_cap_scales_with_available_height_and_floors() {
    // The 0.35 factor: the cap scales with the available height — 560 px
    // of available height cap the block at 196 px, 2000 px at 700 px.
    assert_eq!(tables_cap(560.0), 196.0);
    assert_eq!(tables_cap(2000.0), 700.0);
    // … and the 120 px floor holds at (and below) the tiny-window end.
    assert_eq!(tables_cap(100.0), 120.0);
    assert_eq!(tables_cap(0.0), 120.0);
}
