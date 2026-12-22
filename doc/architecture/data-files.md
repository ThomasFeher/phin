# Data Files

The **Data File Interface**: everything the user can see and edit. The data
directory (default: the current directory, configurable via the TOML
configuration) holds all state; deleting it loses everything, copying it to
another machine is a full backup. All files are plain text, human editable,
diff-able. Restates the accepted decisions "File based storage" (append-only
variant) and "Content-hash transaction ids".

## CSV codec (all `.csv` files)

Fixed here (plan item 2.1, the codec the core implements): the rules below are
the shared codec of every `.csv` file, and every store module of plan item 2.3
follows them. The `testdata/` fixtures of plan item 0.3 carry the separator and
the `# columns:` header comment.

| Rule | Detail |
|------|--------|
| Separator | `;` (semicolon) — **fixture-backed**. |
| Comments | Lines starting with `#` are comments; also the header preamble. Empty and whitespace-only lines are ignored on read. |
| Quoting | Fields are quoted with `"` when they contain `;`, `"` or leading/trailing spaces; `"` inside a quoted field is doubled (`""`). |
| Newlines | A field must never contain a raw newline; a record split over two lines is a hard error. |
| Line endings | CRLF tolerated on read, LF written on write. |
| Empty columns | Optional columns may be empty (empty string between separators). |
| Header | There is **no** header line; the column order is fixed by this spec and documented in a `# columns:` comment at the top of each file — **fixture-backed**. |

## Transaction id format

- `id` = short content hash over the normalized fields
  (`date`, `amount`, `currency`, `description`, `counterparty`, source
  identity), written as **lowercase hexadecimal** in the first column of
  every file and used as the join key in every protocol message.
- Fixed here (plan item 2.2): the hash is SHA-256 over the normalized fields
  joined by `|` — `date|amount|currency|description|counterparty|source` with
  the source reduced to its file name — and the id is the first 10 lowercase
  hex characters of that digest, e.g. `39945b2fed`. An annotation id uses the
  same 10 characters of a `sha256(source|text|items)` digest (`plugin-protocol.md`).
- Identical content gets an **occurrence suffix**: the first occurrence keeps
  the bare hash, the second gets `<hash>#2`, the third `<hash>#3`.
- Consequences (accepted): re-importing the same statement from a different
  path yields the same id and deduplicates; a hand-edited transaction line
  silently becomes a *different* transaction, orphaning its overrides and
  annotations — the core lists orphans and reports them. Refine only through
  overrides and annotations, never by editing a transaction line.

## Append-only rule

- `transactions.csv` holds **facts and is only ever appended to**; existing
  lines are never rewritten, re-sorted or deleted by the core. Refinements
  (annotations, overrides) live in side files keyed by transaction id.
- `annotations.csv` and `overrides.csv` are append-only as well: a
  superseded entry stays in the file, the **last** entry for an id wins.
- `categories.csv` and `rules/*` are directly editable (rewritten by
  hand). The core may write `categories.csv` in exactly two cases: it
  seeds the starter category set when the file is absent, and it appends
  one row on the `add-category` command; it never rewrites or deletes
  older rows. The file is therefore **not** append-only in the sense
  above — hand rewrites stay possible. Among the rule files, only
  `rules/90-learned.txt` is appended by the core.
- Every write is atomic: write a temporary file, rename it into place. A
  crash therefore never leaves a half-written file, and a cancelled command
  discards its partial result.
- Idempotence: before appending, the core skips candidates whose id is
  already known.

## Files

### `transactions.csv` — facts, never edited in place

Columns: `id;date;amount;currency;description;counterparty;source`

| Column | Type | Meaning |
|--------|------|---------|
| `id` | hex + optional `#N` | Content-hash transaction id, join key. |
| `date` | `YYYY-MM-DD` | Normalized date. |
| `amount` | `i64` minor units | Integer cents; negative = expense, positive = income. Never floating point. |
| `currency` | ISO-4217 code | Carried as a field although only one settlement currency is supported (provisional decision "Single currency"). |
| `description` | text | Merchant/reference text as printed on the statement. |
| `counterparty` | text | Counterparty name as recognized by the importer. |
| `source` | text | Provenance: the file the transaction was extracted from. |

The category of a transaction is **not** a column: classification is derived
on every read from `rules/` plus `overrides.csv` plus, when a model is
configured, the optional decision model (see `models/` and
`architecture.md`, "Classification is Derived, never Stored").

### `annotations.csv` — information from other sources (mail)

Columns: `id;ref;text;items;source;confidence`

| Column | Type | Meaning |
|--------|------|---------|
| `id` | hex + optional `#N` | Annotation id, its own content hash. |
| `ref` | transaction `id` or empty | Linked transaction; empty = orphan/pending, not linked. |
| `text` | text | The annotation as extracted from the mail. |
| `items` | text | Purchased items, `|`-separated; may be empty. Within this column `\|` is a literal `|` and `\\` a literal `\` (escaping applies to this column only). |
| `source` | text | Provenance: the mbox file (and folder) it came from. |
| `confidence` | `0…1` decimal | Confidence of the automatic link; low-confidence links stay pending for the user to confirm or reject. |

Mail data never creates a transaction (R002). Fixed here (plan item 2.4): the
column set and the `|` separator inside `items` are the format.

**Escaping inside `items`.** A purchased item can itself contain `|` (legal in
an RFC 2822 subject), so within `items` only, `\` is an escape character: `\|`
denotes a literal `|`, `\\` a literal `\`. Every other sequence denotes
itself: a `\` before any other character keeps its backslash, a lone trailing
`\` likewise, and there is no malformed-escape error. The writer escapes `\`
first, then `|`. On read, empty items are dropped after trimming, as before.
**No escaping applies to any other column**: `;` and `"` are handled by the CSV
codec above, and a `|` inside `text` or `source` is harmless because those
columns never split.

### `overrides.csv` — user-made classification of one transaction

Columns: `id;category;reason`

| Column | Type | Meaning |
|--------|------|---------|
| `id` | transaction `id` | The transaction this override fixes. |
| `category` | `parent:child` | Category path in the tree. |
| `reason` | text | Why the user chose it (shown in listings). |

Precedence: **user override > learned rule > built-in rule**. An override
for an unknown id is stored and reported as an orphan on read. When a
decision model is configured, it is consulted only when neither an override
nor any rule matched, and its result is used only if its best score reaches
the configured threshold (`classifier.threshold`, default `0.4`); below it
the transaction stays `unknown`. Full precedence: **user override > rules >
decision model (score ≥ threshold) > unknown**; the model result is never
stored (see `architecture.md`, "Classification is Derived, never Stored").
Draft, not yet
accepted: the `overrides.csv` column set is fixed here; architecture.md only
requires that the user can override the classification of one transaction.

### `categories.csv` — the category tree

Columns: `parent;name`

| Column | Type | Meaning |
|--------|------|---------|
| `parent` | category name or empty | Parent node; empty = root node. |
| `name` | text | Node name; the full path is `parent:child` (e.g. `food:supermarket`). |

Order in the file is the display order and is preserved.

### `rules/*` — one rule per line

- Extension convention: user files use the `.rules` extension, while the core-appended learned-rule file is `rules/90-learned.txt`.
- Syntax: `pattern -> category`, `#` starts a comment, empty lines ignored.
  The separator is the ASCII `->`; the unicode arrow `→` is NOT accepted.
- Pattern markers on the pattern side: a leading `words:` marks a comma-separated
  word list, a leading `regex:` marks a Rust `regex` pattern, no marker means
  literal text.
- Precedence: a LATER rule beats an EARLIER one within a file. Files are read
  in the order given by a NUMERIC FILENAME PREFIX (`rules/10-built-in.rules`,
  `rules/50-user.rules`, `rules/90-learned.txt`, names sorted lexically):
  built-in rules first, user files in between, learned rules last. Learned
  rules therefore sit in the highest-prefix file and stay distinguishable from
  hand-written ones.
- Learned rules go to the highest-prefix file so that hand-written and generated
  rules stay distinguishable; learned rules are shown to the user and can be
  disabled.
- Fixed here (plan item 7.5): the `testdata/` fixtures hold one single
  `rules/sample.rules` without a numeric prefix; the numeric-prefix convention
  above is what the core reads, that fixture file only shows the rule syntax.

### `state/` — machine state, not user data

| Path | Meaning |
|------|---------|
| `state/core.lock` | Lock file of the running core daemon: the address it listens on plus its nonce (see `core-protocol.md`). Written at daemon start-up, removed on exit. |
| `state/markers.csv` | Import markers, one record per source file so the mail importer can resume incrementally. Uses the CSV codec above; columns `path;mtime;size;offset`, documented in a `# columns:` comment. A corrupt marker file is treated as empty, i.e. everything is reprocessed. Fixed here (decision 8, plan item 2.7); the deferral to plan item 4.5 is superseded. |
| `state/classifier-cache.csv` | Cached sentence embeddings of already-encoded transaction texts: columns `text_key;dim;embedding` (text key = first 20 hex of the SHA-256 of the trimmed scoring text), with a `# identity:` comment stamping the configured model (its id plus the registry file digests). Machine state, regenerable: a changed identity, a corrupt line, or a missing file just means re-encoding; deleting the file loses nothing but time. Like `models/`, this is cache, not facts, and the core never reads it back into anything the user sees directly. |

### `models/` — cached model weights, machine state

| Path | Meaning |
|------|---------|
| `models/<registry-id>/` | Cache of the weights of the optional decision model named by `classifier.model` (see "Configuration"), one directory per registry id. The directory holds exactly the registry's files: `config.json`, `tokenizer.json`, `model.safetensors`. The cache is checked — and, when incomplete, filled by a download (one download per store into this one cache) — at the FIRST classifier use, never at core start-up. Writes are atomic (a temporary file plus rename into place) and every downloaded file is sha256-verified against the built-in, hash-pinned model registry before use; a file that fails the check is discarded and the model stays off for the session, and a cached file that fails the check is re-fetched and replaced atomically, the bytes it replaced kept beside it as `.bak` — cache residue, not facts. Like `report/`, this is regenerated, not facts: deleting the directory loses nothing that cannot be re-downloaded. The pinned default model id is `sentence-transformers/paraphrase-multilingual-MiniLM-L12-v2`. |

### Generated documents

`report/` holds the rendered analysis documents the `report` command writes
(`report/<year>.<ext>` for one year, `report/all.<ext>` for the whole dataset;
extensions `md`, `html`, `pdf`, `ods`). They are **output, not facts**: they are
rewritten in place (an atomic temporary file plus rename, the previous version
kept as `<path>.bak`), they are never read back by the core, and deleting them
loses nothing that cannot be regenerated.

### Configuration (TOML)

Keys: which interface, which mail folders to scan, which plugins, which
analysis plugins (`analysis_plugins`), which converters, `core.address`,
`core.port`, `core.idle_timeout` (idle timeout
of the core daemon, in whole seconds; absent means 900, the 15 minutes
without commands of `core-protocol.md`), `classifier.model`,
`classifier.threshold`, data directory (default: current directory).
Fixed here (plan item 3.6): the configuration file is `phin.toml`
inside the data directory — the data directory is the ONLY place it is read,
there is no XDG-style or environment-variable fallback.

Fixed here (issue #16): the two classifier keys are `classifier.model`, a
string naming an entry of the built-in model registry, and
`classifier.threshold`, a float in `(0,1]` with default `0.4` (the score
gate of the decision model). Absent `classifier.model` ⇒ no decision model:
classification is rules plus overrides only, exactly as before. An unknown
model id is a configuration problem the core reports as a warning and runs
rules-and-overrides-only for the session; a failed download is handled the
same way (the core warns at the FIRST classifier use, where the download of
the cache happens, and continues without the model). Start-up never
downloads: it keeps only the unknown-model-id warning.

Fixed here (plan 2026-12-15, T13): `phin.toml` is **seeded**. At session open —
before it reads any configuration and before it connects to or spawns the core
daemon — the INTERFACE writes the file into a data directory that holds no
`phin.toml` at all (the D28 rule of `categories.csv`, applied to the
configuration, so that a store without any configuration is not dead). The
seeded file is exactly this text, and its keys are all KNOWN keys of this
section:

    # phin configuration of this data directory — your file, edit it freely.
    #
    # The interface wrote these defaults because the store had no `phin.toml`.
    # Every key of `doc/architecture/data-files.md` ("Configuration (TOML)") may
    # be added here; a key this file does not name keeps its documented default.

    [classifier]
    # The decision model that classifies a transaction when neither an override
    # nor any rule matched. The value must name an entry of the built-in,
    # hash-pinned model registry; any other value turns the classifier off and
    # classification stays rules and overrides only.
    # The weights are NOT downloaded at start-up: the FIRST analysis that uses
    # the classifier performs the one download and reports its progress then.
    model = "sentence-transformers/paraphrase-multilingual-MiniLM-L12-v2"
    # How close the best score of the model must be to accept its category, a
    # float in (0, 1].
    threshold = 0.4

The seed is atomic (temporary file plus rename, the data directory created when
it is missing) and it NEVER rewrites an existing `phin.toml` — present is
present, even an empty or unparseable one, which keeps today's read-and-warn
path. A seed that cannot be written (an unwritable store) warns on stderr and
the interface opens anyway. `absent ⇒ no decision model` (D17) is therefore
reached only through a `phin.toml` that exists and names no model, or through a
failed seed; a store that simply had no configuration gets the classifier ON.
Seeding is the interface's work and never the core's: the core reads and
reports the file exactly as documented above.

Fixed here (plan item 4.4b): "which plugins" is the literal key `plugins`,
an array of executable path strings (e.g.
`plugins = ["./importers/bank-x"]`), one entry per plugin importer of
`plugin-protocol.md`. Relative paths resolve against the data directory,
absolute paths are kept as given. A `plugins` key that is not an array of
strings, and an entry whose executable does not exist, are configuration
problems the core reports; neither reads as "no plugins configured".

Fixed here (plan item 5.5): "which analysis plugins" is the literal key
`analysis_plugins`, an array of executable path strings (e.g.
`analysis_plugins = ["./analyses/biggest"]`), one entry per analysis plugin of
`plugin-protocol.md`. Relative paths resolve against the data directory,
absolute paths are kept as given — the same rule as `plugins` — and a key that
is not an array of strings, an entry whose executable does not exist, and an
entry that is not executable are configuration problems the core reports; none
reads as "no analysis plugins configured".

Fixed here (plan item 7.5): the configured path is the ONLY argv element of the
plugin process, so a plugin that needs arguments is configured as a WRAPPER
SCRIPT whose own first line carries them; the core never appends an argument of
its own. Three worked examples live in `plugins/importer-rust/`,
`plugins/importer-python/` and `plugins/analysis-rust/`.

## Fixture note

The `testdata/` fixtures of plan item 0.3 use the columns documented above
(`transactions.csv`, `categories.csv`, `rules/sample.rules`) but are
**provisional**: if a fixture and this file disagree, this file is the
contract and the fixtures get fixed.
