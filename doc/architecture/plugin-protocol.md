# Plugin Protocol

Between the **core** (host side) and a **plugin process** (external
executable). Same JSON-Lines encoding as the Core Protocol, different
vocabulary: `probe`, `extract` for importers, `analyse` for analyses.
Restates the accepted decision "Plugin interface as external process" in
`doc/architecture/architecture.md`.

## Process lifecycle

- A plugin must be executable; it is started as a separate process by the
  core: one process per plugin per file-run for an importer (the `probe` and
  the `extract` of one file are answered by the SAME child, and the next file
  gets a fresh one), one process per plugin per run for an analysis plugin
  (one request per requested analysis name). Fixed here (plan item 7.5, the
  wording architecture.md leaves open): architecture.md only says plugin
  processes are "started and stopped on demand by the core". Fixed here
  (issue #14): the child that answers an `analyses` listing request MAY be
  the same child or a separate spawn — the core's lister uses its own spawn,
  finished like every other plugin child.
- Plugins are discovered from the configuration (list of executables):
  importer plugins from the `plugins` key, analysis plugins from the
  `analysis_plugins` key (see `data-files.md`).
- The core writes requests to the plugin's stdin, reads responses from its
  stdout, one JSON object per line.
- The core `probe`s every configured importer for a file, then `extract`s
  from the ones that answered `supported: true`.
- A plugin that fails must not break the whole run: an importer that crashes
  or answers with an invalid line is recorded by a warning **naming the
  plugin** by its configured path and naming the file, and the import
  CONTINUES with that file counted as failed; a failing analysis plugin
  leaves the run going with a warning of its own and no table for the request
  that failed (risk: "Plugin protocol is untyped", "PDF text extraction
  quality").
- The core ends a plugin whose answer does not arrive in the one overall
  window of its process, and records a warning naming the plugin's CONFIGURED
  path and the file; the import run CONTINUES with that file counted as
  failed. Fixed here (plan item 7.5): the window is the DEFAULT 60 s of both
  hosts — one total budget per plugin process, not a fresh window per read —
  and NO configuration key exists for it yet (a future amendment). The Core
  Protocol code `plugin-failed` is the code the daemon reserves for a failed
  external process: it is emitted for a converter that ran and failed during
  `report`, NOT for a failing importer; the run-level Core Protocol code of
  the converter-missing case is `converter-missing`.

## Transactions on the wire

A transaction object as exchanged with plugins and analyses (fields per the
Domain Model in architecture.md):

<!-- test-example id=plugin-transaction-object -->
```json
{"date":"2024-01-03","amount":-3999,"currency":"EUR","description":"REWE MARKT 12","counterparty":"REWE MARKET","source":"bank_a.pdf"}
```

- `amount` is an integer in minor units, negative = expense.
- `source` is the provenance: the file the transaction was extracted from.
- Plugins need not send `id`: the core computes the content-hash id and the
  occurrence suffix (see `data-files.md`). Fixed here (plan item 7.5): a plugin
  may omit `id`, and if one sends it the core DISCARDS it and recomputes its
  own — the id stays the content hash of the core, never the plugin's choice.

## `probe` (importer)

Core → plugin:

<!-- test-example id=plugin-probe-request -->
```json
{"v":1,"cmd":"probe","file":"/data/statements/2024/bank_a.pdf","kind":"bank-statement"}
```

Plugin → core:

<!-- test-example id=plugin-probe-response -->
```json
{"v":1,"event":"probe","supported":true,"kind":"bank_a","name":"bank-a-importer"}
```

`supported` is mandatory; it is the only field the core insists on. `kind`
names the concrete dialect (used for logging and for choosing among several
importers). Fixed here (plan item 7.5, and 4.4b for the `kind` itself): both
the `name` of a probe response and the `kind` of a request exist — architecture.md
only requires that importers answer `supported` for a file. The core ALWAYS sends
`kind`, never only `file`: on a `probe` request it is the one kind the core
knows, `bank-statement`, for every file it probes, and on an `extract` request it
is the dialect the plugin named (or the configured name, when it named none). It
is therefore never absent and never mere advice. The core does not use the
response's `name` either: the identity of a plugin on the core side is its
CONFIGURED path string, so `name` is logging only for the plugin.

## `extract` (importer)

Core → plugin:

<!-- test-example id=plugin-extract-request -->
```json
{"v":1,"cmd":"extract","file":"/data/statements/2024/bank_a.pdf","kind":"bank_a"}
```

Plugin → core, one transaction per line, then a terminator:

<!-- test-example id=plugin-extract-response -->
```json
{"v":1,"event":"transactions","date":"2024-01-03","amount":-3999,"currency":"EUR","description":"REWE MARKT 12","counterparty":"REWE MARKET","source":"bank_a.pdf"}
{"v":1,"event":"transactions","date":"2024-01-09","amount":-5990,"currency":"EUR","description":"DINNER ZUR LEITZ","counterparty":"ZUR LEITZ","source":"bank_a.pdf"}
{"v":1,"event":"end"}
```

Fixed here (plan item 7.5, and 4.4b): `kind` on the extract request is taken
from the `kind` the plugin reported in its `probe` response; architecture.md
only fixes that the core `probe`s and then `extract`s from the importers that
answered `supported`. Fixed here (plan item 4.4b): that `kind` is never empty —
a plugin that reports `supported: true` without naming a `kind` gets the
dialect the core resolved for it (the configured plugin name) back on the
`extract` request. The terminator line `{"event":"end"}` is fixed here;
architecture.md only says "`extract` returns candidate transactions as
JSON-Lines". The core deduplicates by id and appends only unknown ids, so
`extract` may return duplicates and need not be exact about them.

A plugin importer for a file that is NOT of the `mbox` dialect may also emit
**annotation** objects (mail never creates a transaction, R002):

<!-- test-example id=plugin-extract-annotation -->
```json
{"v":1,"event":"annotation","text":"PayPal payment to Amazon Services","items":["1x book, 1x ebook"],"source":"mail_paypal.mbox","confidence":0.9}
{"v":1,"event":"end"}
```

Accepted (plan item 7.6): the core ACCEPTS an `annotation` event from a plugin
importer and stores it as a pending annotation. `text` and `source` are
required strings, `items` is an optional array of strings (absent means no
item), `confidence` an optional number. The core RECOMPUTES the annotation id
with the very formula a mail annotation uses — `sha256(source|text|items)` cut
to 10 hex characters — and stores the row with an EMPTY `ref` and confidence
`0.4` REGARDLESS of the number the plugin sent: the wire carries no link
evidence, so the plugin's own confidence is read only to be rejected when it is
not a number at all. `source` is reduced to the FILE NAME (the basename), which
is what that id is computed from and what the `source` column of
`annotations.csv` holds. A plugin annotation is NEVER linked automatically —
the automatic link of the mailbox path needs date, amount and counterparty,
none of which the wire carries — the user confirms or rejects it with
`confirm-annotation`, and `list-pending` is what lists exactly these 0.4 rows.
A malformed annotation object (a missing `text` or `source`, an `items` element
that is no string, a `confidence` that is no number) reports that plugin as
failing for the file, the same way an invalid transaction line does.

A plugin importer must NOT claim the `mbox` dialect. The `annotation` channel
applies to NON-`mbox` files only: a file the core accepts as `mbox` runs
through the core's OWN mail-annotation path (its marker, its own annotation
builder, its automatic linking), and the annotations a plugin emitted for that
file are not consulted there at all. The `kind` a plugin answers on a `probe`
is echoed back into which path the file takes, so a plugin that names `mbox`
loses its own annotations; the shipped examples of `plugins/` therefore name
their own dialects.

## `analyse` (analysis plugin)

Core → plugin, the full current dataset in one line:

<!-- test-example id=plugin-analyse-request -->
```json
{"v":1,"cmd":"analyse","name":"biggest-spendings","transactions":[{"date":"2024-01-03","amount":-3999,"currency":"EUR","description":"REWE MARKT 12","counterparty":"REWE MARKET","source":"bank_a.pdf","category":"food:supermarket"}],"categories":[{"parent":"","name":"food"},{"parent":"food","name":"supermarket"}],"year":2024}
```

Plugin → core, a table the core renders natively as Markdown/HTML (PDF and
ODS go through the external converters):

<!-- test-example id=plugin-analyse-response -->
```json
{"v":1,"event":"table","name":"biggest spendings 2024","columns":["date","description","amount"],"column_types":["date","text","money"],"rows":[["2024-01-03","REWE MARKT 12",-3999]]}
{"v":1,"event":"end"}
```

Fixed here (plan item 7.5): `year` on the analyse request is part of the
request; architecture.md does not name that field.
Fixed here (plan item 5.5): the table shape — `columns` of strings, `rows` of
arrays, amounts as integer minor units — and the optional `column_types` list,
which names the type of every column because the core renders and sums them
differently. `column_types` has one entry per column, in column order, and each
entry is one of `money`, `count`, `date`, `text`; a `money` or `count` cell is a
JSON number in minor units (integer, never a decimal), a `date` or `text` cell a
JSON string. When `column_types` is absent the core infers the type from the
column name: `amount`, `income`, `expense`, `net` or `balance` → `money`;
`count` or `transactions` → `count`; `date` → `date`; anything else → `text`.
Fixed here (plan item 5.5, pinned by the Phase-5 host): the `categories` list
arrives in the tree's depth-first pre-order — every parent before its children,
the roots in `categories.csv` file order; `year` is `null` when the request
asked for no year (a plugin analyses the whole dataset then); and a transaction
the core could not classify carries `"category": "unknown"`.

### `analyses` (analysis plugin)

The LISTING verb, asking which analysis names the plugin provides (issue #14:
the plugin binary itself is the single source of truth for its names; copying
them into the configuration was rejected). Core → plugin:

<!-- test-example id=plugin-analyses-request -->
```json
{"v":1,"cmd":"analyses"}
```

Plugin → core, the names it provides (the `end` terminator shown under
"`analyse`" then closes the answer, exactly as it closes an `analyse` answer):

<!-- test-example id=plugin-analyses-response -->
```json
{"v":1,"event":"analyses","names":["expense-count"]}
```

Every analysis plugin SHOULD answer this request. A plugin that answers
`error` (for a plugin that does not know the request, the shipped
`unknown-command` answer of "Versioning") or that times out simply declares
NOTHING: the listing is ADVISORY. A declaration never routes the dispatch of
`analyse` — every requested name still goes to every plugin and a plugin
still declines a name it does not know with a bare `end` (decision 22, and
the `analyses` answer grants or refuses nothing).

## Versioning

Same rule as the Core Protocol: every line carries an integer `v`. Fixed here
(plan item 7.5): an absent `v` means `1`; a plugin that receives an unknown
`cmd` must answer an `error` event and keep running. Fixed here (issue #14):
the new `analyses` cmd/event PAIR; the wire version is unchanged — `v` stays
`1`. The event names the
plugin, as architecture.md requires for plugin errors:

<!-- test-example id=plugin-error -->
```json
{"v":1,"event":"error","plugin":"bank-a-importer","code":"unknown-command","text":"unknown command: frob"}
```

The core names the failure with the CONFIGURED path string of the plugin, so
the `plugin` and the `code` of that line are logging-only for the core (its
`text` is what the core reports back), exactly like the `name` of a probe
response.
