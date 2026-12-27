//! The graph foundation of the GUI (plan 2026-12-26, T1+T2): the wire-table →
//! graph data layer plus the T2 rendering entry [`draw_graph`] — the GUI's
//! ONE egui_plot reach (model.rs stays toolkit-free, the hygiene gate). The
//! data layer ([`graph_spec_for`]) maps ONE table of the `analyze`
//! result's `tables` payload onto a [`GraphSpec`] by EXACT column-shape match
//! — the `columns` names plus the `column_types`, never the table name — so
//! the five known analyses get their decided graph configuration and every
//! unknown table gets [`None`] (it stays a plain table).
//!
//! The module's only `core` reach is the canonical money printer behind
//! [`money_text`] (D2=C — the TUI precedent: core VALUE types + money printer,
//! NO transport or daemon logic).
//!
//! Value semantics: a [`Series`] value is `Some(f64)` for a plottable cell —
//! a JSON integer in minor units (money) or a whole count — and `None` for
//! every skipped cell: the per-cell `"overflow"` marker (money columns only;
//! count cells are never markers) and any non-numeric cell. Rendering must
//! treat `None` as "no point/no bar", NEVER as 0.

use serde_json::Value;

use core::domain::money;
use egui_plot::Bar;
use egui_plot::BarChart;
use egui_plot::HoverPosition;
use egui_plot::Legend;
use egui_plot::Line;
use egui_plot::Plot;
use egui_plot::PlotPoints;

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
/// column count is skipped ENTIRELY (defensive — it feeds neither `x_labels`
/// nor any [`Series`], so the two stay aligned 1:1). Empty `rows` — or a
/// missing `rows` key — yields empty `x_labels`/`values`; the rendering side
/// (T2) skips the graph then.
pub fn graph_spec_for(table: &Value) -> Option<GraphSpec> {
    let catalog = catalog_for(table)?;
    let columns = string_list(table, "columns")?;
    let empty_rows = Vec::<Value>::new();
    let rows = match table.get("rows") {
        Some(Value::Array(rows)) => rows.as_slice(),
        _other => empty_rows.as_slice(),
    };

    let mut x_labels = Vec::<String>::with_capacity(rows.len());
    let mut values = vec![Vec::<Option<f64>>::new(); catalog.numeric.len()];
    for row in rows.iter() {
        let cells = match row.as_array() {
            Some(cells) if cells.len() == columns.len() => cells,
            _other => continue,
        };
        x_labels.push(label_cell(&cells[catalog.x_column]));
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
    });
}

/// Render minor units as the canonical money text — a direct delegation to
/// [`money::print`] (D2=C: the GUI reaches the ONE canonical formatter, the
/// TUI precedent; this module is view-side, outside model.rs's hygiene gate).
/// The graphs' axis labels and tooltips (T2/T3) go through here.
pub fn money_text(minor_units: i64) -> String {
    return money::print(minor_units);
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
// T2 — the rendering entry: [`mode_labels`] and [`draw_graph`], the GUI's ONE
// egui_plot reach (view-side; model.rs stays toolkit-free, the hygiene gate).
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

/// Draw ONE graph of the analyze tables: a line plot (default mode) or a
/// grouped bar chart (alternate mode, `toggled`), beside its table (D4=A —
/// the view places them side-by-side). `id` is the POSITIONAL plot id —
/// unique per table position (the view passes `format!("graph-{}", index)`),
/// so same-named tables never collide. Only [`GraphKind::Cashflow`] renders
/// in T2; every other kind returns WITHOUT drawing (the graceful no-op until
/// T3 — no panic), and an empty spec (no kept rows, or every cell skipped)
/// draws nothing either. `None` values are omitted — a line gap or a missing
/// bar, NEVER a 0 point (the module's value semantics).
pub fn draw_graph(ui: &mut egui::Ui, id: &str, spec: &GraphSpec, toggled: bool) {
    if spec.kind != GraphKind::Cashflow {
        return;
    }
    let plottable = spec
        .series
        .iter()
        .any(|series| series.values.iter().any(Option::is_some));
    if !plottable {
        return;
    }
    let axis = spec.axes.first().copied().unwrap_or(AxisKind::Money);
    let labels = &spec.x_labels;
    let mut plot = Plot::new(id)
        .height(220.0)
        .legend(Legend::default())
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
    plot.show(ui, |plot_ui| {
        if toggled {
            // Grouped bars: one chart PER SERIES (distinct names → distinct
            // legend entries/colors), the `count` bars of a row slot centered
            // on the slot by [`grouped_bar_argument`]; a `None` cell gets NO
            // bar.
            let width = (0.8 / spec.series.len() as f64).min(0.3);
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
                                    width,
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
                        .width(width)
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
