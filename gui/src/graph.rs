//! The graph foundation of the GUI (plan 2026-12-26, T1+T2+T3): the
//! wire-table → graph data layer plus the rendering entry [`draw_graph`]
//! (T2's framework + T3's four remaining kinds) — the GUI's ONE egui_plot
//! reach (model.rs stays toolkit-free, the hygiene gate). The
//! data layer ([`graph_spec_for`]) maps ONE table of the `analyze`
//! result's `tables` payload onto a [`GraphSpec`] by EXACT column-shape match
//! — the `columns` names plus the `column_types`, never the table name — so
//! the five known analyses get their decided graph configuration and every
//! unknown table gets [`None`] (it stays a plain table).
//!
//! The module's only `core` reach is the canonical money printer behind
//! [`money_text`] and [`money_text_with_currency`] (D2=C — the TUI precedent:
//! core VALUE types + money printer, NO transport or daemon logic).
//!
//! Value semantics: a [`Series`] value is `Some(f64)` for a plottable cell —
//! a JSON integer in minor units (money) or a whole count — and `None` for
//! every skipped cell: the per-cell `"overflow"` marker (money columns only;
//! count cells are never markers) and any non-numeric cell. Rendering must
//! treat `None` as "no point/no bar", NEVER as 0.

use serde_json::Value;

use core::domain::money;
use egui::Align2;
use egui::emath::Rangef;
use egui_plot::AxisHints;
use egui_plot::Bar;
use egui_plot::BarChart;
use egui_plot::HPlacement;
use egui_plot::HoverPosition;
use egui_plot::Legend;
use egui_plot::Line;
use egui_plot::Plot;
use egui_plot::PlotPoint;
use egui_plot::PlotPoints;
use egui_plot::Text;

/// The cell text an analysis writes when a money fold overflowed `i64` (the
/// emitters' `OVERFLOW_MARKER` — `analyse_categories.rs:103`,
/// `analyse_cashflow.rs:58`, `analyse_stats.rs:83`). It only ever appears in
/// Money cells; a marker cell becomes a `None` value here.
const OVERFLOW_MARKER: &str = "overflow";

/// The graph kind a wire table maps to — decided by the exact column shape,
/// never by the table name (table names carry a year suffix, and the plugin
/// table's name `"expense count …"` uses a SPACE where the command slug is
/// `"expense-count"`).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum GraphKind {
    /// `categories` — `[category,income,expense,net]` /
    /// `[text,money,money,money]`.
    Categories,
    /// `cashflow` — `[month,income,expense,net,balance]` /
    /// `[text,money,money,money,money]`.
    Cashflow,
    /// `monthly-stats` — `[month,transactions,income,expense,"average expense
    /// (truncated)"]` / `[text,count,money,money,money]` — the dual-axis kind.
    MonthlyStats,
    /// `biggest-spendings` — `[date,description,amount]` / `[date,text,money]`;
    /// the `date` column feeds no axis (it is the in-bar text for T3).
    BiggestSpendings,
    /// The `expense-count` plugin table — `[month,count]` / `[text,count]`.
    ExpenseCount,
}

/// The quantity one plot axis carries: money minor units (rendered through
/// [`money_text`]) or a whole count. `axes[0]` of a [`GraphSpec`] is the
/// PRIMARY axis; monthly-stats is the only dual-axis kind (`[Money, Count]`,
/// D3=A).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AxisKind {
    /// An amount in minor units of the settlement currency.
    Money,
    /// A whole count of things.
    Count,
}

/// One plottable column of a table: its exact column name plus one value per
/// KEPT row (see [`graph_spec_for`] for the row rule). `None` = skipped cell
/// (overflow marker or non-numeric) — rendering draws no point/bar for it.
#[derive(Clone, Debug, PartialEq)]
pub struct Series {
    /// The exact column name, e.g. `"average expense (truncated)"`.
    pub name: String,
    /// Aligned 1:1 with the table's kept rows, in wire row order.
    pub values: Vec<Option<f64>>,
}

/// The graph configuration of ONE known table shape, produced by
/// [`graph_spec_for`].
#[derive(Clone, Debug, PartialEq)]
pub struct GraphSpec {
    /// The decided kind for this shape.
    pub kind: GraphKind,
    /// The x-axis label: `"category"`, `"month"` or `"description"`.
    pub x_label: &'static str,
    /// The x-axis category labels, in table row order (kept rows only).
    pub x_labels: Vec<String>,
    /// The numeric columns to plot, in wire column order.
    pub series: Vec<Series>,
    /// The axes to draw; `axes[0]` is the primary axis. monthly-stats is
    /// `[Money, Count]` (D3=A), every other kind a single-element vec.
    pub axes: Vec<AxisKind>,
    /// The per-row date strings of the in-bar text (C3), aligned 1:1 with
    /// the kept rows and `x_labels` — filled from the date column (column
    /// 0) for [`GraphKind::BiggestSpendings`] only, EMPTY for every other
    /// kind.
    pub date_labels: Vec<String>,
}

/// One known table shape: the exact `columns` + `column_types` the wire must
/// carry, the kind it maps to, which column feeds the x-axis labels, and
/// which columns are the numeric series (biggest-spendings plots ONLY its
/// `amount` column — its `date` column feeds no axis).
struct Catalog {
    columns: &'static [&'static str],
    types: &'static [&'static str],
    kind: GraphKind,
    x_label: &'static str,
    x_column: usize,
    numeric: &'static [usize],
}

/// The five exact catalogs (01_research.md G — the contract-pinned column
/// names/types of the four built-ins and the `expense-count` plugin table).
const CATALOGS: [Catalog; 5] = [
    Catalog {
        columns: &["category", "income", "expense", "net"],
        types: &["text", "money", "money", "money"],
        kind: GraphKind::Categories,
        x_label: "category",
        x_column: 0,
        numeric: &[1, 2, 3],
    },
    Catalog {
        columns: &["month", "income", "expense", "net", "balance"],
        types: &["text", "money", "money", "money", "money"],
        kind: GraphKind::Cashflow,
        x_label: "month",
        x_column: 0,
        numeric: &[1, 2, 3, 4],
    },
    Catalog {
        columns: &[
            "month",
            "transactions",
            "income",
            "expense",
            "average expense (truncated)",
        ],
        types: &["text", "count", "money", "money", "money"],
        kind: GraphKind::MonthlyStats,
        x_label: "month",
        x_column: 0,
        numeric: &[1, 2, 3, 4],
    },
    Catalog {
        columns: &["date", "description", "amount"],
        types: &["date", "text", "money"],
        kind: GraphKind::BiggestSpendings,
        x_label: "description",
        x_column: 1,
        numeric: &[2],
    },
    Catalog {
        columns: &["month", "count"],
        types: &["text", "count"],
        kind: GraphKind::ExpenseCount,
        x_label: "month",
        x_column: 0,
        numeric: &[1],
    },
];

/// The axes a kind draws: monthly-stats is the dual-axis kind (D3=A — one
/// plot, the count series pre-scaled into the money range), expense-count is
/// a pure count table, every other kind plots money only.
fn axes_for(kind: GraphKind) -> Vec<AxisKind> {
    return match kind {
        GraphKind::MonthlyStats => vec![AxisKind::Money, AxisKind::Count],
        GraphKind::ExpenseCount => vec![AxisKind::Count],
        GraphKind::Categories | GraphKind::Cashflow | GraphKind::BiggestSpendings => {
            vec![AxisKind::Money]
        }
    };
}

/// The string list a wire table's `columns`/`column_types` key must hold —
/// [`None`] when the key is missing, is not an array, or holds a non-string
/// item (a table that is not a JSON object yields [`None`] the same way).
fn string_list<'a>(table: &'a Value, key: &str) -> Option<Vec<&'a str>> {
    let held = table.get(key)?.as_array()?;
    let mut list = Vec::<&str>::with_capacity(held.len());
    for item in held.iter() {
        list.push(item.as_str()?);
    }
    return Some(list);
}

/// The catalog whose exact `columns` + `column_types` the wire table carries,
/// or [`None`] for every other shape — a missing `column_types` key, a wrong
/// array length, or one differing name/type means "unknown table → no graph".
/// (A catalog match requires the EXACT column list, so duplicate column
/// names never match a known catalog.)
fn catalog_for(table: &Value) -> Option<&'static Catalog> {
    let columns = string_list(table, "columns")?;
    let types = string_list(table, "column_types")?;
    for catalog in CATALOGS.iter() {
        if columns.len() != catalog.columns.len() || types.len() != catalog.types.len() {
            continue;
        }
        let names_match = columns
            .iter()
            .zip(catalog.columns.iter())
            .all(|(held, expected)| held == expected);
        let types_match = types
            .iter()
            .zip(catalog.types.iter())
            .all(|(held, expected)| held == expected);
        if names_match && types_match {
            return Some(catalog);
        }
    }
    return None;
}

/// One cell of a numeric column as a plottable value: a JSON integer (the
/// wire contract for money minor units and counts) → `Some(v as f64)`; the
/// `"overflow"` marker and every other non-numeric cell — including a
/// non-integer JSON number — → [`None`] (defensive; the wire never sends
/// them). i64 values beyond 2^53 lose f64 precision — unrealistic for minor
/// units, accepted.
fn numeric_cell(cell: &Value) -> Option<f64> {
    match cell {
        Value::Number(number) => match number.as_i64() {
            Some(value) => Some(value as f64),
            None => None,
        },
        Value::String(text) if text == OVERFLOW_MARKER => None,
        _other => None,
    }
}

/// One cell of the x-axis column as a category label: the text verbatim; a
/// non-string cell (the wire never sends one) becomes the empty label — the
/// row still keeps its numeric values.
fn label_cell(cell: &Value) -> String {
    match cell {
        Value::String(text) => text.clone(),
        _other => String::new(),
    }
}

/// Map ONE wire table (one entry of the `analyze` result's `tables` payload)
/// onto its [`GraphSpec`], or [`None`] for every shape that is not one of
/// the five exact catalogs — unknown tables get no graph and stay plain rows.
///
/// Rows are walked in wire order; a row whose cell count differs from the
/// column count is skipped ENTIRELY (defensive — it feeds neither `x_labels`,
/// `date_labels`, nor any [`Series`], so all of them stay aligned 1:1).
/// Empty `rows` — or a missing `rows` key — yields empty `x_labels`/
/// `date_labels`/`values`; the rendering side (T2) skips the graph then.
pub fn graph_spec_for(table: &Value) -> Option<GraphSpec> {
    let catalog = catalog_for(table)?;
    let columns = string_list(table, "columns")?;
    let empty_rows = Vec::<Value>::new();
    let rows = match table.get("rows") {
        Some(Value::Array(rows)) => rows.as_slice(),
        _other => empty_rows.as_slice(),
    };

    // The in-bar date text (C3) consumes the biggest-spendings date column
    // — column 0 by its catalog — as per-row strings; every other kind
    // leaves `date_labels` empty.
    let wants_dates = catalog.kind == GraphKind::BiggestSpendings;
    let mut date_labels = Vec::<String>::new();
    let mut x_labels = Vec::<String>::with_capacity(rows.len());
    let mut values = vec![Vec::<Option<f64>>::new(); catalog.numeric.len()];
    for row in rows.iter() {
        let cells = match row.as_array() {
            Some(cells) if cells.len() == columns.len() => cells,
            _other => continue,
        };
        x_labels.push(label_cell(&cells[catalog.x_column]));
        if wants_dates {
            // The same keep rule as `x_labels` — the two stay aligned 1:1;
            // a non-string date cell (the wire never sends one) becomes the
            // empty label, exactly like `label_cell` does for the x column.
            date_labels.push(label_cell(&cells[0]));
        }
        for (slot, column) in catalog.numeric.iter().enumerate() {
            values[slot].push(numeric_cell(&cells[*column]));
        }
    }
    let series = catalog
        .numeric
        .iter()
        .zip(values.into_iter())
        .map(|(column, values)| Series {
            name: columns[*column].to_string(),
            values: values,
        })
        .collect();

    return Some(GraphSpec {
        kind: catalog.kind,
        x_label: catalog.x_label,
        x_labels: x_labels,
        series: series,
        axes: axes_for(catalog.kind),
        date_labels: date_labels,
    });
}

/// Render minor units as the canonical money text — a direct delegation to
/// [`money::print_with_currency`] with the default settlement currency EUR
/// (D2=C: the GUI reaches the ONE canonical formatter, the TUI precedent;
/// this module is view-side, outside model.rs's hygiene gate). The graphs'
/// axis labels and tooltips (T2/T3) go through here.
pub fn money_text(minor_units: i64) -> String {
    return money::print_with_currency(minor_units, "EUR");
}

/// The currency-aware form of the canonical money text — a direct delegation
/// to [`money::print_with_currency`] with the record's OWN currency code:
/// EUR/empty renders the default ` €`, any other code REPLACES it (`12,34
/// USD`). The assign window's entry labels and detail pane (T4) go through
/// here — view-side, outside model.rs's hygiene gate (D2=C).
pub fn money_text_with_currency(minor_units: i64, currency: &str) -> String {
    return money::print_with_currency(minor_units, currency);
}

/// The table's `column_types` as owned strings — the typed input of
/// [`join_cells_typed`]. EMPTY when the key is missing, is not an array, or
/// holds a non-string entry (a malformed wire table: every column then
/// renders untyped — exactly the behavior without the key, never a panic).
pub fn column_types_of(table: &Value) -> Vec<String> {
    return string_list(table, "column_types")
        .map(|types| types.into_iter().map(String::from).collect())
        .unwrap_or_default();
}

/// The view-side typed sibling of `view.rs::join_cells` (D2=C): ONE row of
/// the analyze tables joined for a plain text row, with the table's
/// `column_types` (one entry per column, from [`column_types_of`]) deciding
/// how the NUMERIC cells render — a `"money"`-typed column's integer cell
/// becomes the canonical money text ([`money_text`], the DEFAULT ` €`: the
/// wire carries no per-row currency, `Kind::Money` IS the settlement
/// currency). String cells pass through BARE — the per-cell `"overflow"`
/// marker (a string cell, even in a money column) and every text cell are
/// untouched; every other cell renders as the JSON says (counts/dates keep
/// raw digits). A cell without a type entry (column-count mismatch) falls
/// back to untyped; a non-integer money cell falls back to `cell.to_string()`
/// (never a panic). Non-array input → `String::new()` — the untyped joiner's
/// `_other` arm.
pub fn join_cells_typed(cells: &Value, column_types: &[String]) -> String {
    let row = match cells {
        Value::Array(row) => row,
        _other => return String::new(),
    };
    let mut parts = Vec::<String>::with_capacity(row.len());
    for (index, cell) in row.iter().enumerate() {
        let is_money = column_types.get(index).map(String::as_str) == Some("money");
        match cell {
            Value::String(text) => parts.push(text.to_string()),
            Value::Number(number) if is_money => match number.as_i64() {
                Some(minor_units) => parts.push(money_text(minor_units)),
                None => parts.push(cell.to_string()),
            },
            _other => parts.push(cell.to_string()),
        }
    }
    return parts.join(" | ");
}

/// The height cap of one table's rows block (issue #34, D1): the cap MUST
/// depend on the window height (the user's requirement: "a maximum height
/// depending on the overall window height"), so it is a fraction of the
/// height available at the block's position — and 0.35 / the 120 px floor
/// are the gate-approved defaults, recorded here so they are not
/// "simplified" blindly. PURE (egui-free) so the formula is unit-testable
/// headlessly (D5); consumed by `view::draw_tables`.
pub fn tables_cap(available_height: f32) -> f32 {
    return (available_height * 0.35).max(120.0);
}

/// The x argument of the `index`-th bar of a `count`-wide grouped bar at the
/// categorical slot `slot`: the `count` bars of `width` (plus `gap` between
/// them) centered on `slot` — `slot + (index - (count - 1) / 2) * (width +
/// gap)`.
pub fn grouped_bar_argument(slot: f64, index: usize, count: usize, width: f64, gap: f64) -> f64 {
    return slot + (index as f64 - (count as f64 - 1.0) / 2.0) * (width + gap);
}

/// The pre-scale of the monthly-stats dual axes (D3=A): egui_plot's y-axes
/// share ONE transform, so the count series is multiplied by `factor` into
/// the money range before plotting, and the secondary axis formatter inverts
/// it. `factor == 0.0` — a table whose money values are all zero — means
/// "plot counts UNSCALED": [`scale_count`] and [`unscale_count`] are then the
/// identity.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DualAxisScale {
    /// The multiplication factor of the count series (0.0 = unscaled).
    pub factor: f64,
}

/// The scale of THIS table's data: `factor = money_max_abs / max(count_max,
/// 1.0)` — the count range stretched onto the money range; `0.0` when
/// `money_max_abs == 0.0` (the counts then plot unscaled).
pub fn dual_axis_scale(money_max_abs: f64, count_max: f64) -> DualAxisScale {
    return DualAxisScale {
        factor: money_max_abs / count_max.max(1.0),
    };
}

/// The plot value of a raw count: `count * factor`, or the count itself when
/// `factor == 0.0` (counts plot unscaled).
pub fn scale_count(count: f64, scale: &DualAxisScale) -> f64 {
    if scale.factor == 0.0 {
        return count;
    }
    return count * scale.factor;
}

/// The raw count behind a plotted value: `plot_value / factor`, or
/// `plot_value` itself when `factor == 0.0` — the exact inverse of
/// [`scale_count`], so a round trip is the identity.
pub fn unscale_count(plot_value: f64, scale: &DualAxisScale) -> f64 {
    if scale.factor == 0.0 {
        return plot_value;
    }
    return plot_value / scale.factor;
}

// ----------------------------------------------------------------------------
// T2/T3 — the rendering entries: [`mode_labels`] and [`draw_graph`], the GUI's
// ONE egui_plot reach (view-side; model.rs stays toolkit-free, the hygiene
// gate). T2 built the framework (the cashflow graph); T3 filled in the four
// remaining kinds — every known table shape renders now.
// ----------------------------------------------------------------------------

/// The gap between the bars of one grouped row slot, in slot-width units
/// (T2's decided bar geometry: `width = 0.8 / series_count` capped at 0.3,
/// `gap` this).
const BAR_GAP: f64 = 0.02;

/// The two mode labels of a kind: `(default-mode label, alternate-mode
/// label)`. The per-table toggle button offers the label of the mode the
/// click switches TO (the view shows the default label while the table is in
/// its alternate mode, and vice versa).
pub fn mode_labels(kind: GraphKind) -> (&'static str, &'static str) {
    return match kind {
        GraphKind::Cashflow
        | GraphKind::Categories
        | GraphKind::MonthlyStats
        | GraphKind::ExpenseCount => ("line graph", "bar graph"),
        GraphKind::BiggestSpendings => ("horizontal bars", "vertical bars"),
    };
}

/// The text of ONE axis or hover value: money minor units through the
/// canonical printer ([`money_text`], D2=C), counts as plain integers.
fn axis_text(value: f64, axis: AxisKind) -> String {
    return match axis {
        AxisKind::Money => money_text(value as i64),
        AxisKind::Count => format!("{}", value as i64),
    };
}

/// The plot id of the table at position `index` of the analyze result
/// (T6, user item 4): the POSITIONAL index disambiguates same-kind tables at
/// different positions, and the kind's `Debug` name keeps DIFFERENT analyses
/// from sharing one id — egui_plot stores each plot's transform in its egui
/// memory keyed by the plot id, so a fresh analysis (new kind) gets fresh
/// memory and the default framing instead of inheriting the previous
/// analysis's (possibly empty-looking) view. The mode toggle keeps the SAME
/// id (the view persists across line ↔ bar within a table — intended).
pub fn plot_id(index: usize, kind: GraphKind) -> String {
    return format!("graph-{index}-{kind:?}");
}

/// Draw ONE graph of the analyze tables beside its table (D4=A), in the
/// decided default mode or — `toggled` — the alternate mode: the single-scale
/// kinds (categories, cashflow, expense-count) switch line ↔ grouped bars
/// ([`draw_line_or_grouped_bars`]), monthly-stats switches line ↔ bars on its
/// pre-scaled dual axes (D3=A, [`draw_monthly_stats`]), and biggest-spendings
/// switches horizontal ↔ vertical bars ([`draw_biggest_spendings`]). `id` is
/// the plot id from [`plot_id`] — unique per table position AND kind, so
/// same-named tables never collide and an analysis switch starts from a
/// fresh (default) view. `reset` is the ONE-SHOT reset-view flag (T6, user
/// item 3): when true, the plot's egui_plot memory is rebuilt with the
/// default bounds and a fresh transform THIS frame (`Plot::reset` →
/// `load_or_init_memory`); the view passes a frame-local flag set only by
/// the `reset view` button click — never per frame. An empty spec (no kept
/// rows, or every cell skipped) draws nothing. `None` values are omitted — a
/// line gap or a missing bar, NEVER a 0 point (the module's value semantics).
pub fn draw_graph(ui: &mut egui::Ui, id: &str, spec: &GraphSpec, toggled: bool, reset: bool) {
    let plottable = spec
        .series
        .iter()
        .any(|series| series.values.iter().any(Option::is_some));
    if !plottable {
        return;
    }
    match spec.kind {
        // The single-scale kinds: T2's line/grouped-bar rendering with the
        // bar width the kind decided — T2's formula for the money kinds,
        // the 0.6 the expense-count brief pins for its one bar per month.
        GraphKind::Cashflow | GraphKind::Categories => {
            let width = (0.8 / spec.series.len() as f64).min(0.3);
            draw_line_or_grouped_bars(ui, id, spec, toggled, width, reset);
        }
        GraphKind::ExpenseCount => {
            draw_line_or_grouped_bars(ui, id, spec, toggled, 0.6, reset);
        }
        GraphKind::MonthlyStats => draw_monthly_stats(ui, id, spec, toggled, reset),
        GraphKind::BiggestSpendings => draw_biggest_spendings(ui, id, spec, toggled, reset),
    }
}

/// The line (default) / grouped-bar (alternate) rendering T2 established for
/// the cashflow graph, reused for the other single-scale kinds: one line per
/// series or one grouped-bar chart PER SERIES (distinct names → distinct
/// legend entries/colors), the categorical x-axis from `spec.x_labels`, and
/// the PRIMARY axis (`spec.axes[0]` — money for the money kinds, count for
/// expense-count) formatted by [`axis_text`]. `bar_width` is the decided bar
/// width of the kind; the slot gap is [`BAR_GAP`]. `None` cells are OMITTED —
/// a line gap or a missing bar, never a 0 point. `reset` rebuilds the plot's
/// memory with the default bounds this frame (T6's one-shot reset-view flag).
fn draw_line_or_grouped_bars(
    ui: &mut egui::Ui,
    id: &str,
    spec: &GraphSpec,
    toggled: bool,
    bar_width: f64,
    reset: bool,
) {
    let axis = spec.axes.first().copied().unwrap_or(AxisKind::Money);
    let labels = &spec.x_labels;
    // The legend follows the INSERTION order (T6, user item 1): the series
    // order IS the table-column order, so the legend entries match the
    // left-to-right bar order within a slot (egui_plot sorts alphabetically
    // by default — legend.rs `follow_insertion_order`).
    let mut plot = Plot::new(id)
        .height(220.0)
        .legend(Legend::default().follow_insertion_order(true))
        .x_axis_formatter(move |mark, _range| {
            // The categorical x-axis: a whole, in-range coordinate is a row
            // slot and carries its label; a fractional or out-of-range grid
            // mark carries none.
            let coord = mark.value;
            if coord.fract() == 0.0 && coord >= 0.0 && (coord as usize) < labels.len() {
                labels[coord as usize].clone()
            } else {
                String::new()
            }
        })
        .y_axis_formatter(move |mark, _range| axis_text(mark.value, axis));
    if !toggled {
        // Lines honor the global label formatter; bars ignore it and use
        // their own element formatter instead (egui_plot 0.39).
        plot = plot.label_formatter(move |hover| match hover {
            HoverPosition::NearDataPoint {
                plot_name,
                position,
                ..
            } => Some(format!("{plot_name}: {}", axis_text(position.y, axis))),
            HoverPosition::Elsewhere { .. } => None,
        });
    }
    if reset {
        plot = plot.reset();
    }
    plot.show(ui, |plot_ui| {
        if toggled {
            // Grouped bars: the `count` bars of a row slot centered on the
            // slot by [`grouped_bar_argument`]; a `None` cell gets NO bar.
            for (series_index, series) in spec.series.iter().enumerate() {
                let bars = series
                    .values
                    .iter()
                    .enumerate()
                    .filter_map(|(slot, value)| {
                        value.map(|value| {
                            Bar::new(
                                grouped_bar_argument(
                                    slot as f64,
                                    series_index,
                                    spec.series.len(),
                                    bar_width,
                                    BAR_GAP,
                                ),
                                value,
                            )
                        })
                    })
                    .collect::<Vec<Bar>>();
                if bars.is_empty() {
                    continue;
                }
                plot_ui.bar_chart(
                    BarChart::new(series.name.as_str(), bars)
                        .width(bar_width)
                        .element_formatter(Box::new(move |bar, _chart| axis_text(bar.value, axis))),
                );
            }
        } else {
            // One line per series with plottable points: x is the row index,
            // and a `None` cell is OMITTED from the points (the line connects
            // across the gap — never a 0 point).
            for series in spec.series.iter() {
                let points = series
                    .values
                    .iter()
                    .enumerate()
                    .filter_map(|(slot, value)| value.map(|value| [slot as f64, value]))
                    .collect::<Vec<[f64; 2]>>();
                if points.is_empty() {
                    continue;
                }
                plot_ui.line(Line::new(series.name.as_str(), PlotPoints::new(points)));
            }
        }
    });
}

/// The monthly-stats graph — the dual-axis kind (D3=A): ONE plot whose money
/// series (income, expense, "average expense (truncated)") plot raw minor
/// units while the transactions count series plots PRE-SCALED into the money
/// range. Every egui_plot y-axis shares ONE transform (plot.rs:1300-1303, a
/// single `compute_bounds`), so [`dual_axis_scale`] stretches the count range
/// onto the money range from THIS table's data (factor = max |money| /
/// max(count, 1.0); 0.0 when every money value is zero — the counts then
/// plot unscaled, the T1 helper behavior) and the right-hand axis formatter
/// INVERTS the scale. The legend shows all four series; line mode hovers via
/// the label formatter (the INVERSE scale applied to the hovered plot value),
/// bar mode via the per-chart element formatter. A money cell that carried
/// the `"overflow"` marker is a `None` from T1 — a line gap / a missing bar,
/// never a 0 point (the transactions count is never a marker). `reset`
/// rebuilds the plot's memory with the default bounds this frame (T6's
/// one-shot reset-view flag).
fn draw_monthly_stats(ui: &mut egui::Ui, id: &str, spec: &GraphSpec, toggled: bool, reset: bool) {
    // The catalog pins monthly-stats' column order: series[0] is
    // `transactions` — the ONLY count column — and series[1..] are the three
    // money columns, in wire column order.
    let count_series = &spec.series[0];
    let money_max_abs = spec
        .series
        .iter()
        .skip(1)
        .flat_map(|series| series.values.iter())
        .filter_map(|value| *value)
        .fold(0.0f64, |max, value| max.max(value.abs()));
    let count_max = count_series
        .values
        .iter()
        .filter_map(|value| *value)
        .fold(0.0f64, |max, value| max.max(value));
    let scale = dual_axis_scale(money_max_abs, count_max);
    let count_name = &count_series.name;
    let labels = &spec.x_labels;
    // The legend follows the INSERTION order (T6, user item 1): the series
    // order IS the table-column order (transactions, income, expense,
    // "average expense (truncated)"), so the legend entries match the
    // left-to-right bar order within a slot.
    let mut plot = Plot::new(id)
        .height(220.0)
        .legend(Legend::default().follow_insertion_order(true))
        .x_axis_formatter(move |mark, _range| {
            // The categorical x-axis: a whole, in-range coordinate is a row
            // slot and carries its label; a fractional or out-of-range grid
            // mark carries none.
            let coord = mark.value;
            if coord.fract() == 0.0 && coord >= 0.0 && (coord as usize) < labels.len() {
                labels[coord as usize].clone()
            } else {
                String::new()
            }
        })
        // The dual axes (D3=A): the left (main) axis reads the raw money
        // range, the right axis INVERTS the count pre-scale — both label the
        // ONE shared transform, so the two read the same pixels in their own
        // units.
        .custom_y_axes(vec![
            AxisHints::new_y().formatter(move |mark, _range| money_text(mark.value as i64)),
            AxisHints::new_y()
                .placement(HPlacement::Right)
                .label("transactions")
                .formatter(move |mark, _range| {
                    format!("{}", unscale_count(mark.value, &scale) as i64)
                }),
        ]);
    if !toggled {
        // Lines honor the global label formatter; bars ignore it and use
        // their own element formatter instead (egui_plot 0.39).
        plot = plot.label_formatter(move |hover| match hover {
            HoverPosition::NearDataPoint {
                plot_name,
                position,
                ..
            } => {
                if *plot_name == count_name.as_str() {
                    // The hovered plot value is a SCALED count — the
                    // formatter applies the INVERSE scale (D3=A).
                    Some(format!(
                        "{plot_name}: {}",
                        unscale_count(position.y, &scale) as i64
                    ))
                } else {
                    Some(format!("{plot_name}: {}", money_text(position.y as i64)))
                }
            }
            HoverPosition::Elsewhere { .. } => None,
        });
    }
    if reset {
        plot = plot.reset();
    }
    plot.show(ui, |plot_ui| {
        if toggled {
            // Grouped bars, one chart PER SERIES: the transactions chart
            // plots SCALED counts (the right axis reads them back), the
            // money charts plot raw minor units; a `None` cell gets NO bar.
            let width = (0.8 / spec.series.len() as f64).min(0.3);
            for (series_index, series) in spec.series.iter().enumerate() {
                let is_count = series_index == 0;
                let bars = series
                    .values
                    .iter()
                    .enumerate()
                    .filter_map(|(slot, value)| {
                        value.map(|value| {
                            let plotted = if is_count {
                                scale_count(value, &scale)
                            } else {
                                value
                            };
                            Bar::new(
                                grouped_bar_argument(
                                    slot as f64,
                                    series_index,
                                    spec.series.len(),
                                    width,
                                    BAR_GAP,
                                ),
                                plotted,
                            )
                        })
                    })
                    .collect::<Vec<Bar>>();
                if bars.is_empty() {
                    continue;
                }
                let chart = BarChart::new(series.name.as_str(), bars).width(width);
                let chart = if is_count {
                    chart.element_formatter(Box::new(move |bar, _chart| {
                        format!("{}", unscale_count(bar.value, &scale) as i64)
                    }))
                } else {
                    chart.element_formatter(Box::new(move |bar, _chart| {
                        money_text(bar.value as i64)
                    }))
                };
                plot_ui.bar_chart(chart);
            }
        } else {
            // One line per series: the transactions line plots SCALED counts
            // into the money range (D3=A); a `None` cell is OMITTED from the
            // points (the line connects across the gap — never a 0 point).
            for (series_index, series) in spec.series.iter().enumerate() {
                let is_count = series_index == 0;
                let points = series
                    .values
                    .iter()
                    .enumerate()
                    .filter_map(|(slot, value)| {
                        value.map(|value| {
                            let plotted = if is_count {
                                scale_count(value, &scale)
                            } else {
                                value
                            };
                            [slot as f64, plotted]
                        })
                    })
                    .collect::<Vec<[f64; 2]>>();
                if points.is_empty() {
                    continue;
                }
                plot_ui.line(Line::new(series.name.as_str(), PlotPoints::new(points)));
            }
        }
    });
}

/// The biggest-spendings graph: the default mode is HORIZONTAL bars —
/// [`BarChart::horizontal`], one bar per row, the argument (y position) is
/// the row index in TABLE ROW ORDER (largest |amount| first — the
/// deterministic tie-break chain is the contract, the graph must NOT
/// re-sort) and the value is the amount: NEGATIVE money, so the bars extend
/// left from 0 and the auto bounds handle the range; the y-axis tick labels
/// are the descriptions (`x_labels`), the x-axis reads money, and each row's
/// date (`spec.date_labels`, C3) is painted INSIDE its bar at the bar
/// midpoint (`amount / 2` for a bar spanning `[amount, 0]`), CENTER-anchored.
/// The alternate mode is vertical bars — descriptions on the categorical
/// x-axis, money on the y — and ALSO carries the in-bar date text at the bar
/// midpoint, transposed (T6, user item 2: the date text belongs to BOTH
/// modes now). Hover in BOTH modes: "<description>: <money_text(amount)>"
/// via the element formatter. `reset` rebuilds the plot's memory with the
/// default bounds this frame (T6's one-shot reset-view flag).
fn draw_biggest_spendings(
    ui: &mut egui::Ui,
    id: &str,
    spec: &GraphSpec,
    toggled: bool,
    reset: bool,
) {
    // The catalog pins exactly one numeric column: `amount`.
    let amounts = &spec.series[0];
    let labels = &spec.x_labels;
    // The element formatter's Box is 'static (egui_plot 0.39: `Box<dyn Fn>`
    // WITHOUT a lifetime parameter), so the hover closure cannot borrow the
    // labels — it owns a copy of them (at most TOP_DEFAULT descriptions).
    let hover_labels = labels.to_vec();
    if toggled {
        // Vertical bars (alternate mode): x = description (row order),
        // y = amount (money), T2's bar geometry. The legend follows the
        // INSERTION order (T6, user item 1) — one series here, so the order
        // is trivial, but the rule stays consistent across every bar variant.
        let width = (0.8 / spec.series.len() as f64).min(0.3);
        let mut plot = Plot::new(id)
            .height(220.0)
            .legend(Legend::default().follow_insertion_order(true))
            // The categorical x-axis (T7): the descriptions TRUNCATED to the
            // short form — the FULL description stays in the bar hover — with
            // a LOWERED label_spacing. The ~10 categories have a ~40-55px
            // pitch, at/below egui_plot's default 60px X label-spacing
            // minimum, whose thinning hid every label but the row-0 mark (the
            // mark de-dup keeps the row-0 mark's outsized step_size —
            // grid.rs `generate_marks`, axis.rs `add_tick_labels`). The
            // truncation keeps each galley NARROWER than the pitch, so the
            // galley check passes too (tick labels cannot be rotated).
            .custom_x_axes(vec![
                AxisHints::new_x()
                    .label_spacing(Rangef::new(20.0, 40.0))
                    .formatter(move |mark, _range| {
                        // A whole, in-range coordinate is a row slot and carries
                        // its TRUNCATED description; a fractional or out-of-range
                        // grid mark carries none.
                        let coord = mark.value;
                        if coord.fract() == 0.0 && coord >= 0.0 && (coord as usize) < labels.len() {
                            truncate_label(&labels[coord as usize], VERTICAL_AXIS_LABEL_MAX_CHARS)
                        } else {
                            String::new()
                        }
                    }),
            ])
            .y_axis_formatter(move |mark, _range| money_text(mark.value as i64));
        if reset {
            plot = plot.reset();
        }
        plot.show(ui, |plot_ui| {
            let bars = amounts
                .values
                .iter()
                .enumerate()
                .filter_map(|(row, value)| value.map(|value| Bar::new(row as f64, value)))
                .collect::<Vec<Bar>>();
            if bars.is_empty() {
                return;
            }
            plot_ui.bar_chart(
                BarChart::new(amounts.name.as_str(), bars)
                    .width(width)
                    .element_formatter(Box::new(move |bar, _chart| {
                        biggest_spendings_hover(&hover_labels, bar)
                    })),
            );
            // The in-bar date text (C3, T6 user item 2) — transposed to the
            // vertical mode: each kept row's date sits at the bar midpoint
            // (`amount / 2` for a bar spanning `[amount, 0]` at x = row),
            // CENTER-anchored. A row WITHOUT a plottable amount gets no bar
            // and NO text (the module's value semantics — never a 0 point).
            // The text name stays EMPTY so the items never become legend
            // entries (the legend filters empty names); the explicit id keeps
            // them unique within the plot.
            for (row, value) in amounts.values.iter().enumerate() {
                if let (Some(amount), Some(date)) = (*value, spec.date_labels.get(row)) {
                    plot_ui.text(
                        Text::new("", PlotPoint::new(row as f64, amount / 2.0), date.as_str())
                            .anchor(Align2::CENTER_CENTER)
                            .id(format!("date-{row}")),
                    );
                }
            }
        });
    } else {
        // Horizontal bars (default mode): the argument (y) is the row index
        // in table row order, the value (x) is the amount — negative money,
        // the bars extend left from 0, the auto bounds handle the range. The
        // bar width stays the egui_plot default (0.5 argument units). The
        // legend follows the INSERTION order (T6, user item 1) — one series
        // here, so the order is trivial, but the rule stays consistent.
        let mut plot = Plot::new(id)
            .height(220.0)
            .legend(Legend::default().follow_insertion_order(true))
            .x_axis_formatter(move |mark, _range| money_text(mark.value as i64))
            // The categorical y-axis (the argument axis of a horizontal bar)
            // (T7): the FULL descriptions — they fit vertically (~15px tall
            // at the ~20px pitch of 10 categories) — with a LOWERED
            // label_spacing: the default 20px Y minimum sits at the ~20px
            // pitch, whose thinning hid every label but the row-0 mark (the
            // mark de-dup keeps the row-0 mark's outsized step_size —
            // grid.rs `generate_marks`, axis.rs `add_tick_labels`). The
            // lowered range puts the pitch above `.min` (labels paint) and at
            // or above `.max` (full opacity).
            .custom_y_axes(vec![
                AxisHints::new_y()
                    .label_spacing(Rangef::new(8.0, 16.0))
                    .formatter(move |mark, _range| {
                        // A whole, in-range coordinate is a row slot and carries
                        // its description; a fractional or out-of-range grid mark
                        // carries none.
                        let coord = mark.value;
                        if coord.fract() == 0.0 && coord >= 0.0 && (coord as usize) < labels.len() {
                            labels[coord as usize].clone()
                        } else {
                            String::new()
                        }
                    }),
            ]);
        if reset {
            plot = plot.reset();
        }
        plot.show(ui, |plot_ui| {
            let bars = amounts
                .values
                .iter()
                .enumerate()
                .filter_map(|(row, value)| value.map(|value| Bar::new(row as f64, value)))
                .collect::<Vec<Bar>>();
            if bars.is_empty() {
                return;
            }
            plot_ui.bar_chart(
                BarChart::new(amounts.name.as_str(), bars)
                    .horizontal()
                    .element_formatter(Box::new(move |bar, _chart| {
                        biggest_spendings_hover(&hover_labels, bar)
                    })),
            );
            // The in-bar date text (C3): each kept row's date sits at the
            // bar midpoint (`amount / 2` for a bar spanning `[amount, 0]`),
            // CENTER-anchored. A row WITHOUT a plottable amount gets no bar
            // and NO text (the module's value semantics — never a 0 point).
            // The text name stays EMPTY so the items never become legend
            // entries (the legend filters empty names); the explicit id keeps
            // them unique within the plot.
            for (row, value) in amounts.values.iter().enumerate() {
                if let (Some(amount), Some(date)) = (*value, spec.date_labels.get(row)) {
                    plot_ui.text(
                        Text::new("", PlotPoint::new(amount / 2.0, row as f64), date.as_str())
                            .anchor(Align2::CENTER_CENTER)
                            .id(format!("date-{row}")),
                    );
                }
            }
        });
    }
}

/// The hover text of a biggest-spendings bar: "<description>: <
/// money_text(amount)>" — the description is the row at the bar's argument
/// (the row index, in table row order). The FULL description — the axis
/// labels of the vertical variant are truncated (T7), the hover is not.
fn biggest_spendings_hover(labels: &[String], bar: &Bar) -> String {
    let row = bar.argument as usize;
    let description = match labels.get(row) {
        Some(text) => text.as_str(),
        None => "",
    };
    return format!("{description}: {}", money_text(bar.value as i64));
}

/// The truncation length of the VERTICAL variant's x-axis descriptions (T7):
/// the truncated label (`N` chars + "…") must stay NARROWER than the
/// category pitch at the acceptance window (860×640) or egui_plot's galley
/// check hides it anyway (axis.rs `add_tick_labels`: a tick label is skipped
/// when the pitch is smaller than the label's rendered width).
///
/// MEASURED headless at 860×640 with the app's actual font stack (egui's
/// built-in Ubuntu-Light 13px — eframe's SystemFontProvider is a
/// FALLBACK-ONLY provider, it never replaces the built-in proportional
/// font): the steady-state vertical pitch is ~49px (the y-axis strip
/// remembers the money-axis thickness after the first frame post-toggle;
/// plot.rs `compute_bounds`/axis-thickness memory). The widest N=3
/// truncation is ~41px ("AMA…") — a ~8px (16%) margin; N=4 would fit by
/// only ~0.5px and would paint just 5/10 labels on the one transient frame
/// right after the toggle (pitch ~41px there), so N=3 is the robust choice.
const VERTICAL_AXIS_LABEL_MAX_CHARS: usize = 3;

/// The short form of a categorical description for the VERTICAL variant's
/// x-axis tick labels (T7): the first `max_chars` CHARS of `label` plus a
/// "…" ellipsis — UTF-8-SAFE (counted and taken in `char`s, NEVER bytes;
/// descriptions carry multi-byte chars like "ä"/"ü"), and the ellipsis is
/// appended ONLY when the label is actually longer than `max_chars` (a label
/// that already fits comes back VERBATIM). This is the axis-label rendering
/// concern ONLY: `GraphSpec.x_labels` keeps the full descriptions, and the
/// bar hover ([`biggest_spendings_hover`]) shows the full description too.
pub fn truncate_label(label: &str, max_chars: usize) -> String {
    if label.chars().count() <= max_chars {
        return label.to_string();
    }
    let head: String = label.chars().take(max_chars).collect();
    return format!("{head}…");
}
