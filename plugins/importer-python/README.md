# importer-python — example plugin importer (Python)

A shipped, runnable EXAMPLE plugin importer for phin (plan item 7.2), written in
plain Python 3 with the standard library only (`json`, `sys`, `os.path`). It
reads the SAME one documented sample format as `plugins/importer-rust` and
answers it on the SAME wire, field for field; it is not a supported bank
parser. Its contract is proven by the shared harness
`core/tests/plugin_contract.rs` — the same five legs the Rust example passes.

## The `simple-csv` statement format

A file is a `simple-csv` statement iff its first non-empty line is exactly
`# phin-simple-statement v1`. The next non-empty line is a header
`date;amount;currency;description;counterparty` (skipped, never parsed). Each
later non-empty, non-`#` line must have EXACTLY 5 `;`-separated fields:
`date` = `YYYY-MM-DD`, `amount` = signed integer MINOR UNITS (no separators, no
decimal point), `currency` = 3 upper-case letters, `description` = non-empty,
`counterparty` = may be empty. `sample/statement.csv` is byte-identical to the
Rust example's sample, so the two examples are held to the same expected
transactions.

A malformed data row answers one `error` line (`code` `bad-row`, naming the
line number) and the `end` terminator, with no transactions. The plugin never
sends an `id`: the core computes the content-hash id, and `source` is the
basename of the requested file.

## Enabling it

There is nothing to build. Name the script in `<data dir>/phin.toml`, where a
relative path is resolved against the data directory:

```toml
plugins = ["./importers/importer-python.py"]
```

One entry is ONE argv element — the program itself, with no arguments — so
**the file must be executable** (`chmod +x importer.py`, with the
`#!/usr/bin/env python3` line as its first line): the core passes the file
itself to `execve`, exactly as it would a compiled binary. A plugin that needs
arguments must be configured through a shell wrapper script. Running it as
`python3 importer.py` works just as well, which is what the test-suite
fixtures of the core do with their own fakes.
