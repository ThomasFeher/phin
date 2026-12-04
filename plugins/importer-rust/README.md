# importer-rust — example plugin importer

A shipped, runnable EXAMPLE plugin importer for phin (plan item 7.1), written
in Rust. It reads ONE documented sample format; it is not a supported bank
parser. Its contract is proven by the shared harness
`core/tests/plugin_contract.rs`, the same check the built-in importers pass.

## The `simple-csv` statement format

A file is a `simple-csv` statement iff its first non-empty line is exactly
`# phin-simple-statement v1`. The next non-empty line is a header
`date;amount;currency;description;counterparty` (skipped, never parsed). Each
later non-empty, non-`#` line must have EXACTLY 5 `;`-separated fields:
`date` = `YYYY-MM-DD`, `amount` = signed integer MINOR UNITS (no separators, no
decimal point), `currency` = 3 upper-case letters, `description` = non-empty,
`counterparty` = may be empty. `sample/statement.csv` is the example input the
plugin and the harness agree on.

A malformed data row answers one `error` line (`code` `bad-row`, naming the
line number) and the `end` terminator, with no transactions. The plugin never
sends an `id`: the core computes the content-hash id, and `source` is the
basename of the requested file.

## Enabling it

Build it with the workspace (`cargo build --workspace`), then name the
executable in `<data dir>/phin.toml`:

```toml
plugins = ["/abs/path/to/target/debug/importer-rust"]
```

A relative path is resolved against the data directory. One entry is ONE argv
element — the executable, with no arguments — so a plugin that needs arguments
must be configured through a shell wrapper script.
