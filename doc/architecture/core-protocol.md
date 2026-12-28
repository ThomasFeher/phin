# Core Protocol

Between an **interface process** (CLI, TUI, GUI) and the **core daemon**.
Commands in, events out. Restates the accepted decisions of
`doc/architecture/architecture.md` ("Daemon transport and discovery",
"Separate user interface / two processes", "One Interchange Format").

## Transport

| Fact | Value | Source |
|------|-------|--------|
| Framing | JSON-Lines: one JSON object per line, `\n` terminated, UTF-8. The framing is **not** configurable. | accepted |
| Carrier | TCP stream on `127.0.0.1`, one connection per session. TCP, not a Unix domain socket, so Windows and macOS work without platform-specific code. | accepted |
| Address | `core.address` and `core.port` in the TOML configuration, default `127.0.0.1:47623`. Both the host and the port are configuration keys; nothing else about the carrier is. | accepted |
| Sharing | Several interface processes may share one daemon; the core serializes commands, so commands from different interfaces interleave **whole-command-by-whole-command**, never line by line. | accepted |
| Shutdown | The core exits after an idle timeout — the `core.idle_timeout` key of the configuration, an integer number of **seconds**, default **900** (15 minutes) without commands or streamed events — or on an explicit `shutdown` command. A **running** command is not idle time: the window restarts when a command starts, at every `progress` or `log` line streamed while it runs, and when its terminal event is written (see below). The lock file is removed on exit. | accepted |

The daemon an interface starts for itself is configured by its command line as
well as by the configuration file, so that the interface and the daemon cannot
disagree about the address the daemon binds: the interface hands the child
`--serve` (daemon mode) plus `--address=HOST`, `--port=PORT`, `--data-dir=PATH`
and `--idle-timeout=SECONDS`, carrying the values it resolved. In the child, a
flag that WAS given wins over the matching configuration key (`core.address`,
`core.port`, `core.idle_timeout`); a flag that was not given falls back to that
key, and an absent key falls back to the defaults above.

The idle window is ONE clock shared by all connections of a daemon, never one
clock per connection: a session that has read at least one command line
restarts the clock from that line, and restarts it again when the command it
received wrote its terminal event — a command that is still running is NOT
idle time, it is the clock's own START — while a session that read no command
line at all contributes its whole length, which the shared clock adds up. The
timeout is therefore counted "without commands", not "without interfaces", and
never against a command that is running: the long silent middle of a command
consumes nothing, because the window restarts at the command's START and again
at its COMPLETION. The read timeout of one connection is the remainder of the
shared window, never a fresh window — measured from the last of those restarts
— and while a command is in flight on an interface's connection the interface
blocks WITHOUT a read timeout at all: a finite deadline would kill every
command longer than the window. The connection of a running command is never
the one that catches an idle exit. If the daemon goes away while a command is
in flight, the socket's close ends the read: the close of the connection IS the
liveness signal; there is no keepalive or heartbeat event in this protocol.

## Lock file and discovery

The core daemon writes `state/core.lock` inside the data directory at start-up.
It contains the address the daemon listens on and a **nonce** that identifies
this daemon instance. Format (plain text, one value per line, `#` comments
allowed):

```text
address=127.0.0.1:47623
nonce=6f2c1a48e0b7d9c3
```

Fixed here (plan item 3.6, accepted in 7.5): the key names `address` and
`nonce`, the `key=value` line format and the `#` comments of `state/core.lock`
are the format; architecture.md only says the lock file "contains the address
and a nonce".

Discovery strategy (accepted): **connect to an existing daemon, otherwise
start one.**

1. The interface reads `core.address`/`core.port` from the configuration and
   `state/core.lock` from the data directory.
2. If a lock file exists **and can be read**, the interface connects to the
   **configured** address and performs the handshake, using the nonce read
   from the lock file. The lock file is read for the nonce only, never for the
   address: the daemon
   listens on the configured address, so a lock file that disagrees with the
   configuration fails the handshake and is treated as stale. On success the
   interface reuses the running daemon and does **not** remove the lock file
   on exit. Fixed here (plan item 3.6, accepted in 7.5): architecture.md says
   only that the interface "reads the lock file, connects and performs the
   handshake"; the choice of the configured address over the address in the
   lock file is the rule.
3. A lock file that exists but **cannot be read** is neither an absent lock
   file nor a failed handshake: no handshake can even be attempted, and the
   interface reports an error naming the **configured** address and starts
   **no** daemon, because the daemon that wrote the lock is not known to be
   gone. As elsewhere in this list, liveness of a process id is never used as
   the test, so nothing here establishes that the writer is gone: a daemon
   started here would collide with one that may still be holding that address,
   and the flow has no way to tell which listener is ours.
   Fixed here (plan item 3.6, accepted in 7.5): architecture.md carries this
   rule as a bullet; what this ordered list must add is that the case is cut
   off BEFORE the spawn step, since it is decided at the lock read.
4. On a failed or missing handshake the interface starts a core daemon
   process, which connects to the configured address, performs the handshake
   and writes the lock file. The child is started with its standard
   streams detached (`Stdio::null()`): a background daemon must not hold
   the interface's pipes or terminal open (a piped `phin import | grep`
   would otherwise wait for the daemon's idle timeout for EOF).
5. A port occupied by an unrelated process fails the handshake and is
   reported as an error naming the configured address; the interface never
   sends commands to an unknown process. Liveness of a process id is never
   used as the test, because a port can be reused.

## Handshake

The handshake is the `version` command plus the nonce from the lock file,
performed **before any other command**. The daemon answers with the same
nonce; a mismatch or a missing answer means the listener is not our daemon.

Interface → daemon:

<!-- test-example id=core-handshake-request -->
```json
{"v":1,"cmd":"version","nonce":"6f2c1a48e0b7d9c3"}
```

Daemon → interface:

<!-- test-example id=core-handshake-response -->
```json
{"v":1,"event":"hello","version":1,"nonce":"6f2c1a48e0b7d9c3","session":"core-1","store":"0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef"}
```

Fixed here (plan item 3.6, accepted in 7.5; the `store` token added by decision
I5 of the 2026-12-15 plan): the nonce is simply echoed and the `session` field
is informational. The daemon answers with the session id `core-<nonce>`,
derived from the nonce of its own lock file, so the value identifies this
daemon instance; the `session` value of the example above is literal text kept
short on purpose, the value on the wire carries the nonce. The shape of the
`hello` payload — `version`, `nonce`, `session`, `store` — is fixed here;
architecture.md does not fix it.

The `store` field carries the daemon's **store identity token**: the lowercase
hex SHA-256 of the bytes of the store directory path the daemon serves —
`std::fs::canonicalize` of the data directory when it succeeds, the absolute
path as handed to the core when it does not (a fresh store). The token is
computed by the core, not by `proto`, and its wire form is exactly 64
lowercase hex characters; the value of the example above is literal text,
like the session. The answer of an OLDER build may carry no `store` field at
all — such a daemon reports no store identity.

The interface compares this token with the token it computes the same way over
its OWN data directory, after the nonce echo passed: a mismatch, or a missing
`store` field, is a typed refusal NAMING THE CONFIGURED ADDRESS and both
tokens (the wording for the missing field being "reports no store identity"),
and NEVER starts a second daemon — the address IS held by a live phin daemon,
just not THIS store's, and the nonce echo alone only proves it is *a* phin
daemon, not this store's. A stale lock whose port was reused by another
store's daemon must therefore never become a silent command stream into the
wrong store.

The daemon **accepts a connection only if its first frame is a `version`
handshake** (nonce: 16 lowercase hex chars). Any other first frame is refused
with an `error` event carrying code `handshake-required` and the connection is
closed. An interface that does not receive `hello` treats the connection as
failed.

Both sides of the handshake are bounded, and neither bound is a hang: reading
the `hello` answer of a connection times out after **5 seconds**, and the wait
for a daemon the interface started to appear at the configured address is
bounded by **5 seconds** of polling as well. Either bound expiring is a failed
handshake — the interface does not sit waiting for the daemon's idle timeout
(15 minutes) to notice a daemon that never comes.

## Versioning

Every line — command and event alike — carries an integer `v` field, the
protocol version. Fixed here (plan item 3.1, accepted in 7.5): an absent `v`
means `1`; a line whose `v` is higher than the daemon's supported version is
rejected with an `error` event. The handshake compares versions before any
command is sent.

The vocabulary is **data driven**: command names and their parameters are
described in a table that both sides read, so adding a command does not
require changes in the interface layer. The tables below are that table.

## Commands

Commands are verb first. All known commands:

| Command | Parameters | Meaning |
|---------|------------|---------|
| `version` | `nonce` | Handshake only; the echo and the answer's store identity prove the listener is our daemon for THIS store. |
| `import` | `path` | Import one file **or a directory of files** (bank statement PDF, mbox) via the importers. |
| `report` | `format`, optional `year` | Render an analysis document (`markdown`, `html`, `pdf`, `ods`). |
| `analyze` | `name`, optional `year` | Run one analysis by name and return its table(s). |
| `set-category` | `id`, `category`, `reason` | Override the classification of one transaction and learn a rule. |
| `confirm-annotation` | `annotation`, `id` \| `reject` | Accept or reject an automatic annotation link. |
| `list-pending` | – | List low-confidence (pending) annotation links. |
| `cancel` | – | Cancel the command currently running. |
| `shutdown` | – | Exit the daemon and remove the lock file. |
| `list-analyses` | – | Answer one `result` whose payload names every analysis name the daemon accepts: the built-ins and the names declared by configured analysis plugins. |
| `list-categories` | – | Answer one `result` whose payload `tables` holds the one table `categories`: every node of the `categories.csv` tree, in the file order of that file. |
| `list-unclassified` | optional `year` | Answer one `result` whose payload `tables` holds the one table `unclassified`: the stored transactions whose classification resolved to `unknown` **after** the decision model, in the date order of the store and then by `id`. |
| `add-category` | `name`, optional `parent` | Append one node to the `categories.csv` tree: the node `name` under `parent` (a `parent:child` path; the last segment is the immediate parent). Never rewrites the file. |

The parameter names of `confirm-annotation` and `list-pending` are fixed here;
architecture.md only requires that pending links are "listed by the UI so the
user can confirm or reject them". `list-pending` reads the annotation rows of
`annotations.csv` through the last-wins fold of the append-only file and lists
the rows whose `ref` is empty **and** whose `confidence` is exactly the
automatic-link pending value (`0.4`): the annotations linking is waiting on.
`confirm-annotation` answers each of them: the `id` alternative writes the
link — the annotation keeps its `id` and text and becomes a replacement row
with the target transaction's `id` as `ref` and the link confidence (`0.9`),
appended to the file while the superseded row stays in it — and the `reject`
alternative keeps the annotation stored but orphan: empty `ref`, confidence
`0.0`. Re-listing shows neither of them any more.

Import example (`path` names one file, or a directory whose files are imported
one by one; re-importing a file or a directory whose content was already
imported appends nothing a second time):

<!-- test-example id=core-command-import -->
```json
{"v":1,"cmd":"import","path":"/data/statements/2024/bank_a.pdf"}
```

Import result: `added` counts the transactions the run appended, `annotations`
the annotations it appended, and `linked` the annotations among those it
appended that ended linked.

<!-- test-example id=core-event-result-import -->
```json
{"v":1,"event":"result","cmd":"import","added":12,"annotations":3,"linked":2}
```

`list-pending` takes no parameter and answers one `result` whose `pending` is
the list of the pending annotation links; each entry carries the annotation's
`annotation` (its id), `text`, `source` and `confidence` — exactly the fields
a UI needs to name the annotation and let the user decide.

<!-- test-example id=core-command-list-pending -->
```json
{"v":1,"cmd":"list-pending"}
```
<!-- test-example id=core-event-result-pending -->
```json
{"v":1,"event":"result","cmd":"list-pending","pending":[{"annotation":"ann00000001","text":"PayPal payment to SUPERMARKET; DELICATES","source":"mail_paypal.mbox","confidence":0.4}]}
```

## Events

Events the interface consumes: `result`, `progress`, `log`, `error`,
`cancelled`. The core emits exactly one `result` (or `error`/`cancelled`) per
command; `progress` and `log` may appear any number of times in between.
Fixed here (plan item 3.4, accepted in 7.5): the "exactly one" rule is stated
nowhere in architecture.md; it is inferred from the Runtime View examples, where
every command ends with a single `result` event, and it holds for every terminal
event of a command.

Progress:

<!-- test-example id=core-event-progress -->
```json
{"v":1,"event":"progress","done":12,"total":30,"file":"bank_a.pdf","cmd":"import"}
```

One command's `progress` events may fall in INDEPENDENT phases (each phase
has its own `total`; the counters of one phase never continue another's), and
the optional `unit` field says what `done`/`total` count. `unit: "bytes"` is
byte-counted — the model download of a classifier, `file` naming the model
file being fetched:

<!-- test-example id=core-event-progress-bytes -->
```json
{"v":1,"event":"progress","cmd":"analyze","done":221457152,"total":492837888,"file":"model.safetensors","unit":"bytes"}
```

An absent `unit` (the shape above) counts items, as before; an interface that
does not know `unit` ignores the field (the unknown-field rule) and still
sees the counters.

Log:

<!-- test-example id=core-event-log -->
```json
{"v":1,"event":"log","level":"info","text":"probe: bank_a importer supported"}
```

Result of a classification correction (matches the Runtime View example in
architecture.md; `affected` is the number of transactions the learned rule
now covers):

<!-- test-example id=core-command-set-category -->
```json
{"v":1,"cmd":"set-category","id":"3f9a1c7e","category":"food:supermarket","reason":"user"}
```
<!-- test-example id=core-event-result-affected -->
```json
{"v":1,"event":"result","cmd":"set-category","affected":183}
```

Result of a report:

<!-- test-example id=core-event-result-report -->
```json
{"v":1,"event":"result","cmd":"report","format":"html","year":2024,"path":"report/2024.html"}
```

`analyze` runs one analysis plugin by name and returns its tables: `tables` is
the list of tables the analysis produced, each with `name`, `columns`, the
`column_types` of those columns, and `rows` (the cells in the order of
`columns`). An unknown analysis name is answered with an `error` event whose
`code` is `unknown-command` and whose `text` names the name and the known
analyses.

<!-- test-example id=core-command-analyze -->
```json
{"v":1,"cmd":"analyze","name":"biggest-spendings","year":2024}
```
<!-- test-example id=core-event-result-analyze -->
```json
{"v":1,"event":"result","cmd":"analyze","name":"biggest-spendings","year":2024,"tables":[{"name":"biggest spendings 2024","columns":["date","description","amount"],"column_types":["date","text","money"],"rows":[["2024-01-24","MEGA MART 04",-123456]]}]}
```

`list-analyses` takes no parameter and answers one `result` whose `analyses`
is the list of the names `analyze` accepts: every built-in analysis and every
name a configured analysis plugin declares. Each entry carries the `name` and
the `source` of where it comes from (`builtin` or `plugin`), so an interface
can show the analysis names without holding a list of them of its own. A name
listed here is a name `analyze` accepts; an unknown `name` stays refused as
above.

<!-- test-example id=core-command-list-analyses -->
```json
{"v":1,"cmd":"list-analyses"}
```
<!-- test-example id=core-event-result-list-analyses -->
```json
{"v":1,"event":"result","cmd":"list-analyses","analyses":[{"name":"categories","source":"builtin"},{"name":"cashflow","source":"builtin"},{"name":"monthly-stats","source":"builtin"},{"name":"biggest-spendings","source":"builtin"},{"name":"expense-count","source":"plugin"}]}
```

`list-categories` takes no parameter and answers one `result` whose `tables`
holds exactly ONE table in the `analyze` shape (`name`, `columns`,
`column_types`, `rows`): the table `categories`, its columns `parent` and
`name`, both `text`. A row whose `parent` cell is empty names a root node. The
rows come in the FILE ORDER of `categories.csv` (`data-files.md`: "Order in the
file is the display order and is preserved") — never sorted, never folded,
never rebuilt from a tree.

<!-- test-example id=core-command-list-categories -->
```json
{"v":1,"cmd":"list-categories"}
```
<!-- test-example id=core-event-result-list-categories -->
```json
{"v":1,"event":"result","cmd":"list-categories","tables":[{"name":"categories","columns":["parent","name"],"column_types":["text","text"],"rows":[["","food"],["food","supermarket"]]}]}
```

`list-unclassified` takes the optional `year` and answers one `result` whose
`tables` holds exactly ONE table, `unclassified`: its columns are `id` (`text`),
`date` (`date`), `amount` (`money`), `currency` (`text`), `description` (`text`)
and `counterparty` (`text`). Its rows are the stored transactions whose
classification is `unknown` AFTER every rung of the precedence of `data-files.md`
— user override, rules, then the decision model — has had its say: exactly the
transactions the prompt flow of the interfaces asks the user about. The rows are
sorted by date and then by `id`; a `year` selects the transactions of that year
(the same four-digit-prefix rule the other year filters use), and a year that
holds no unclassified transaction answers a HEADER-ONLY table — a `result`,
never an error.

<!-- test-example id=core-command-list-unclassified -->
```json
{"v":1,"cmd":"list-unclassified","year":2024}
```
<!-- test-example id=core-event-result-list-unclassified -->
```json
{"v":1,"event":"result","cmd":"list-unclassified","year":2024,"tables":[{"name":"unclassified","columns":["id","date","amount","currency","description","counterparty"],"column_types":["text","date","money","text","text","text"],"rows":[["3f9a1c7e","2024-01-24",-123456,"EUR","MEGA MART 04","MEGA MART"]]}]}
```

`add-category` appends ONE row to `categories.csv` — append-only, the bytes
already in the file are never rewritten (`data-files.md`) — and answers one
`result` naming the node it appended under `category`, written as the
`parent:name` path (`name` alone when the node is a root). It refuses a `name`
that is empty, that contains a `;` or a `:` (neither a store column nor a tree
path can hold one), that equals the reserved `unknown`, or that names a node the
tree already holds ANYWHERE (node names are unique across the tree); it refuses a
`parent` that is not a path of the tree. Both refusals leave every data file
untouched. Appending the EXACT row already in the file writes nothing and still
answers the `result`, with one `log` warning saying so.

<!-- test-example id=core-command-add-category -->
```json
{"v":1,"cmd":"add-category","name":"chores","parent":"leisure"}
```
<!-- test-example id=core-event-result-add-category -->
```json
{"v":1,"event":"result","cmd":"add-category","category":"leisure:chores"}
```

`confirm-annotation` answers one `result` naming the confirmed `annotation`
and the `ref` the annotation now carries (empty for a `reject`); the plan's
re-listing of `list-pending` then no longer holds it.

<!-- test-example id=core-command-confirm-annotation -->
```json
{"v":1,"cmd":"confirm-annotation","annotation":"ann00000001","id":"3f9a1c7e"}
```
<!-- test-example id=core-event-result-confirm -->
```json
{"v":1,"event":"result","cmd":"confirm-annotation","annotation":"ann00000001","ref":"3f9a1c7e"}
```

<!-- test-example id=core-command-confirm-annotation-reject -->
```json
{"v":1,"cmd":"confirm-annotation","annotation":"ann00000002","reject":true}
```

Error:

<!-- test-example id=core-event-error -->
```json
{"v":1,"event":"error","cmd":"import","code":"unknown-command","text":"unknown command: frob"}
```

Fixed here (plan item 3.4 and 3.6, accepted in 7.5): the `code` values are
`unknown-command`, `plugin-failed`, `converter-missing`, `io`, `busy`,
`handshake-required`. `handshake-required` is the refusal of a connection whose
first frame was not a `version` handshake; it carries no `cmd`, because no
command was ever run on that connection.

`set-category` may additionally report `unknown-transaction` (the `id` names no
stored transaction), `unknown-category` (the `category` names no node of the
`categories.csv` tree), or `invalid-parameter` (a parameter — the `reason` —
carries a line break, which no line of `overrides.csv` can hold) as the `code`
of its `error` event; every one of those refusals leaves every data file
untouched.

`confirm-annotation` may additionally report `unknown-annotation` (no stored
annotation row names the given `annotation` id, the fold included) or
`unknown-transaction` (the `id` alternative names no stored transaction) as
the `code` of its `error` event; both refusals leave every data file
untouched. A confirmation that changes nothing — the stored annotation row
already carries exactly that `ref` and confidence — answers the same
`result`, writing nothing.

`add-category` may additionally report `unknown-category` (the `parent` names no
path of the `categories.csv` tree — the `text` names the offending segment and
the names that were available at that point), `invalid-parameter` (the `name` is
empty, carries a `;` or a `:`, equals the reserved `unknown`, or names a node the
tree already holds) or `io` (the store could not be read or written) as the `code`
of its `error` event; every one of those refusals leaves every data file
untouched, because the append is decided in memory BEFORE the file is written.

## Cancellation

The interface sends `cancel` while a command is running. The core finishes
the **current item**, discards the partial result and answers `cancelled`.
Nothing is half written to the data files, because writes happen per file,
atomically (write temporary file, rename).

<!-- test-example id=core-command-cancel -->
```json
{"v":1,"cmd":"cancel"}
```
<!-- test-example id=core-event-cancelled -->
```json
{"v":1,"event":"cancelled","cmd":"import"}
```

Fixed here (plan item 3.5, accepted in 7.5): `cancel` applies to the most recent
command of this interface process; with several interfaces sharing one daemon,
`cancel` cancels the command that the same connection most recently sent.

## Shutdown

<!-- test-example id=core-command-shutdown -->
```json
{"v":1,"cmd":"shutdown"}
```

The daemon exits and removes `state/core.lock`. Fixed here (plan item 3.5,
accepted in 7.5): the daemon does not answer the `shutdown` command; the closed
stream is the signal.

## Unknown input

An unknown command or an unparseable line is answered with an `error` event
and the daemon stays alive; the stream never resynchronizes on a partial
line. Fixed here (plan item 3.5, accepted in 7.5): this error-recovery
behaviour follows architecture.md's "validate strictly on the core side" risk
mitigation.

Fixed here (issue #27, accepted at the 2026-12-28 plan gate): the
still-unterminated input of one connection has **no maximum size** — the
pending buffer grows to the peer's largest legitimate frame, and a frame
carries no protocol maximum: `list-unclassified`, for example, answers every
unclassified transaction in one `result` however large the store. Nothing is
dropped for size alone: a peer that streams without a line end keeps the
connection pending until the line ends or the connection breaks. The former
64 KiB bound was a resource limit of this transport, not a rule of the
protocol, and is removed (issue #27).
