# Phin

## Description

Phin is an accounting software for personal finance management. It imports
bank statements from PDF files and mail notifications from mbox files, then
stores the resulting transactions in plain, human-editable CSV files. Categories
are derived on every read from rule files and per-transaction overrides, never
stored as a fixed enumeration in code. A single core daemon holds the pipeline
and talks to user interfaces over a JSON-Lines protocol on a local TCP address.
Everything is idempotent: the data directory is the full state, and re-running
an import produces the same result.

## Interfaces

There are three user interfaces plus one core daemon:

- **CLI** (`cli/`) — command-line client.
- **TUI** (`tui/`) — terminal user interface.
- **GUI** (`gui/`) — graphical user interface.
- **Core daemon** (`core/`) — the engine; interfaces are thin clients that
  speak the Core Protocol (JSON-Lines commands in, events out) over a local
  TCP stream on `127.0.0.1`, default port `47623` (configurable via
  `core.address` / `core.port`).

## Build

```sh
cargo build --workspace
cargo test --workspace
```

The workspace contains the packages `proto`, `core`, `cli`, `tui`, `gui`, the
two example plugin packages `plugins/importer-rust` and
`plugins/analysis-rust`, and the integration-test package `tests`. The Python
example under `plugins/importer-python/` is not a Cargo package and is not
built. `cargo test --workspace` is the gate every change has to pass.

## Running the daemon + CLI

You normally do not start the daemon by hand: the CLI, the TUI and the GUI all
connect to a running daemon or spawn one, finding it through the lock file
`state/core.lock` inside the data directory. An idle daemon exits on its own
after 15 minutes without commands (the `core.idle_timeout` key, default `900`
seconds); the interfaces spawn a new one when they find no lock file.

Every interface takes the same two global flags ahead of the command, and only
`--flag=value` is accepted (`--data-dir=PATH` also selects the data directory
the daemon works in). This is the usage text `cli/src/args.rs` prints, verbatim
— the header names the program `phin`, while the binaries actually built are
`phin-cli`, `phin-tui`, `phin-gui` and `phin-core`:

```text
usage: phin [GLOBAL FLAGS] COMMAND [ARGUMENTS]

global flags (ahead of the command; --flag=value, the last occurrence wins):
  --data-dir=PATH          the data directory to work in (default: the current directory)
  --core-executable=PATH   the core daemon to connect to or spawn (default: the core
                           executable next to this program, else phin-core from PATH)

commands:
  import PATH                        import one file or one directory of files
  analyze NAME [--year=YEAR]         run one named analysis and show its tables
  report FORMAT [--year=YEAR]        render a report (markdown, html, pdf, ods)
  set-category ID CATEGORY           override one classification (the reason is "user")
  confirm-annotation ANNOTATION (--id=TXID | --reject)
                                     accept or reject one pending annotation link
  list-pending                       list the pending annotation links
  list-categories                      list the categories of the tree, in file order
  list-unclassified [--year=YEAR]      list the transactions no rule or model classified
  add-category NAME [PARENT]           append one node to the category tree (PARENT is a parent:child path)
  assign-categories                    ask for a category for each unclassified transaction (interactive)
  shutdown                           exit the daemon
```

`version` (the handshake) and `cancel` are Core Protocol commands, not CLI
verbs: the interfaces send `version` themselves and offer no `cancel` verb.

One session, from an empty data directory to a rendered document:

```sh
./target/debug/phin-cli --data-dir=/tmp/phin-demo import "$PWD/testdata"
./target/debug/phin-cli --data-dir=/tmp/phin-demo report markdown
./target/debug/phin-cli --data-dir=/tmp/phin-demo shutdown
```

The report writes `/tmp/phin-demo/report/all.md` (the `report/` directory of
the data directory). The `phin-tui` and `phin-gui` binaries reach the same
daemon over the same connection-and-spawn path.

The daemon's own flags (`--serve`, `--address=`, `--port=`, `--data-dir=`,
`--idle-timeout=`) are normally not needed: the interfaces hand them to the
child they spawn, and the default address is `127.0.0.1:47623` (the
`core.address` / `core.port` keys of `phin.toml`).

## Mail as annotations (matching expenses to purchases)

A main feature: mail refines the expense record without ever creating a
transaction (requirement R002 — `doc/architecture/architecture.md`, "Mail as
annotation"). Importing a mailbox file yields *annotations*: a merchant hint
from a PayPal receipt, the purchased items of an attached invoice. Every
annotation is matched against the imported transactions automatically.

The importer claims a file named `*.mbox` (case-insensitive), or an
extension-less file that starts with the mbox separator `From ` — the layout
a Thunderbird profile stores its folders in (`ImapMail/<server>/<Folder>`),
which phin reads in place and never modifies.

Import the bank statements first — annotations link onto existing transactions —
then the mailbox. With the bundled fixtures:

```sh
./target/debug/phin-cli --data-dir=/tmp/phin-mail-demo import "$PWD/testdata/bank_a.pdf"
# import: added=6; annotations=0; linked=0
./target/debug/phin-cli --data-dir=/tmp/phin-mail-demo import "$PWD/testdata/mail_paypal.mbox"
# import: added=0; annotations=9; linked=1
```

A transaction is a candidate for a mail fact when its amount equals the fact's
amount, its date lies within ±3 days of the message's `Date:` header, and the
fact's counterparty hint (if any) appears in the annotation's text or items.
The outcome decides what happens next:

- exactly one candidate — the annotation links automatically (confidence 0.9);
- several candidates — the annotation stays *pending* (confidence 0.4) and a
  log line names the candidates;
- none — the annotation is an orphan (confidence 0.0).

Resolve the pending links with the annotation id `list-pending` prints:

```sh
./target/debug/phin-cli --data-dir=/tmp/phin-mail-demo list-pending
./target/debug/phin-cli --data-dir=/tmp/phin-mail-demo confirm-annotation ANNID --id=TXID
./target/debug/phin-cli --data-dir=/tmp/phin-mail-demo confirm-annotation ANNID --reject
```

Confirming appends the decision to `annotations.csv` (append-only storage, so
the pending row folds away instead of being rewritten); the GUI shows the
pending list and the confirm/reject controls, the TUI has no pending view yet —
that step runs through the CLI.

What the mbox importer extracts:

- **PayPal receipts** — `Subject:` exactly `Your PayPal payment receipt`, with
  a `Betrag:` line (the amount, printed sign kept) and a `Grund:` line (the
  counterparty hint). Any other message is ignored unless it carries an
  attachment.
- **PDF attachments** — their statement rows are parsed and flattened into the
  annotation's items (e.g. `2024-02-24 REWE MARKT 12 -34,56 €`); the fact
  amount is the sum of the rows. Extraction needs poppler's `pdftotext`
  installed; an attachment that fails to parse still yields the annotation,
  with empty items.

The log warning `mail importers never yield transactions (R002)` is expected,
not an error. Annotations live in `annotations.csv`
(`id;ref;text;items;source;confidence`) with the mbox they came from as
provenance; re-importing a mailbox is idempotent — the reader resumes from
`state/markers.csv`.

## Data files

All state lives in the data directory (default: the current working directory,
configurable): `transactions.csv`, `annotations.csv`, `overrides.csv`,
`categories.csv`, `rules/*.rules` plus the core-appended `rules/90-learned.txt`
and `state/` (import markers, `core.lock`). `report/` holds the rendered
documents the `report` command writes: output, not facts — they are rewritten
in place and never read back. Storage is append-only CSV; deleting the data
directory loses everything, copying it to another machine is a full backup.

Test fixtures live in `testdata/` (transactions/categories CSVs, sample rules,
bank-statement PDFs, mbox files). They are generated, never edited by hand:

```sh
python3 testdata/generate.py [target-dir]   # defaults to testdata/
```

See `testdata/README.md` for what each fixture simulates.

## Plugins

A plugin is a separate program speaking the Plugin Protocol (JSON-Lines) with
the core as its only customer. Plugins are configured in `<data dir>/phin.toml`
by two keys, `plugins` (importers) and `analysis_plugins` (analyses), each an
array of executable path strings. A relative path resolves against the data
directory, an absolute path is kept as given; an entry must be executable, and
the configured path is the ONLY argv element of the plugin process, so a plugin
that needs arguments is configured through a wrapper script. The core reports
bad plugin configuration as a configuration problem instead of concluding "no
plugins are configured".

Three worked examples ship in the repository, each with its own `README.md`:

- `plugins/importer-rust/` — Rust example importer, built with the workspace;
  reads the `simple-csv` sample format whose marker line is
  `# phin-simple-statement v1`.
- `plugins/importer-python/` — the same format and the same answers, in Python
  3 (standard library only, nothing to build).
- `plugins/analysis-rust/` — Rust example analysis, computing its own analysis
  `expense-count`, reached through `analyze expense-count`.

All three are proven by the shared harness `core/tests/plugin_contract.rs`.

## Docs

- `doc/architecture/architecture.md` — architecture and design decisions.
- `doc/architecture/{core-protocol,plugin-protocol,data-files}.md` — interface
  documentation (Core Protocol, Plugin Protocol, Data File Interface); part of
  the architecture, source of truth for the protocols and the data files.
- `doc/implementation/plan.md` — implementation plan (ground rules).
