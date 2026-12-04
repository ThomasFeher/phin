# analysis-rust — example analysis plugin

A shipped, runnable EXAMPLE analysis plugin for phin (plan item 7.3), written
in Rust. It computes ONE analysis of its own; it is not a copy of the built-in
analyses. Its contract is proven by the shared harness
`core/tests/plugin_contract.rs`, the same check the built-in analyses pass.

## What it computes

`expense-count`: the NEGATIVE amounts of the dataset the core sends (an expense
is stored as a negative minor-unit number), grouped by the `YYYY-MM` prefix of
their `date` and counted per month, ascending. The request's `year` narrows the
rows to the `"{year}-"` date prefix; `year: null` means the whole dataset, not
year 0. Every other analysis name is declined with a bare `end` and no table,
which the core reads as "nothing to add" — no warning.

The table it answers, exactly: `name` `expense count` (or `expense count
<year>`), `columns` `["month","count"]`, explicit `column_types`
`["text","count"]` (a month key is text, never a date), `rows` of
`["2024-01",2]` pairs — then the `end` terminator.

## Enabling it

Build it with the workspace (`cargo build --workspace`), then name the
executable in `<data dir>/phin.toml`:

```toml
analysis_plugins = ["/abs/path/to/target/debug/analysis-rust"]
```

A relative path is resolved against the data directory. One entry is ONE argv
element — the executable, with no arguments — so a plugin that needs arguments
must be configured through a shell wrapper script. Note that `report` asks the
plugins only the four built-in analysis names (`categories`, `cashflow`,
`monthly-stats`, `biggest-spendings`), so this plugin's own table is reached
through `analyze expense-count`.
