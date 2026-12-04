#!/usr/bin/env python3
"""The EXAMPLE plugin importer of plan item 7.2: the SAME `simple-csv` statement
reader as `plugins/importer-rust`, written in stdlib-only Python to show that
the plugin protocol of `doc/architecture/plugin-protocol.md` is language-
independent. It is an EXAMPLE — it parses the one documented sample format,
never a real bank's format — and it passes the SAME harness
(`core/tests/plugin_contract.rs`) the Rust example passes, on the byte-identical
`sample/statement.csv`.

The wire behaviour is therefore IDENTICAL to the Rust example, line for line:

* one JSON object per request line on stdin, answers on stdout, flushed after
  every answer (the core reads with ONE bounded window, so an unflushed answer
  is a timed-out plugin);
* every line carries an integer `v`; an absent `v` means `1`, any other version
  is answered with an `error` line and the process KEEPS RUNNING;
* an unknown `cmd` is answered with an `error` line (`code` `unknown-command`)
  and the process KEEPS RUNNING;
* the `probe` answer never fails: an unreadable or missing file simply declines
  with `supported: false`;
* the `extract` answer is one `transactions` line per row, then the `end`
  terminator; the plugin never sends an `id` — the core computes the content-
  hash id itself;
* `source` on every transaction line is the BASENAME of the request's `file`
  path, which is what the core's id hash uses, so the id of a row does not
  depend on the directory it was read from.

# The `simple-csv` statement format (the plugin's documented format)

A file is a `simple-csv` statement iff its first non-empty line is exactly

    # phin-simple-statement v1

The next non-empty line is a header

    date;amount;currency;description;counterparty

(skipped, never parsed). Each later non-empty, non-`#` line must have EXACTLY
5 `;`-separated fields: `date` = `YYYY-MM-DD`, `amount` = signed integer MINOR
UNITS (no separators, no decimal point), `currency` = 3 upper-case letters,
`description` = non-empty, `counterparty` = may be empty.

The probe reports the pinned dialect `simple-csv`; the core echoes that kind
back on the `extract` request.

Started by the core as the SINGLE argv element — the file itself, through its
`#!` line, which is why the file ships with the executable bit — and, just as
well, as `python3 importer.py`.
"""

import json
import os.path
import sys

# The magic first non-empty line identifying a `simple-csv` statement.
MAGIC = "# phin-simple-statement v1"

# The header line a `simple-csv` statement prints after the magic line;
# skipped, never parsed.
HEADER = "date;amount;currency;description;counterparty"

# The name this example plugin reports in its own answers. The CORE's identity
# for the plugin is the configured `phin.toml` path, never this.
PLUGIN = "importer-python"

# The dialect this plugin recognizes and the kind the core echoes back on the
# `extract` request (`plugin-protocol.md`, "`probe` (importer)").
KIND = "simple-csv"

# The only protocol version this plugin speaks (`plugin-protocol.md`,
# "Versioning").
PROTOCOL = 1

# The number of `;`-separated fields of one data row.
FIELDS = 5

# The largest amount the wire can carry: the core's `amount` is a signed 64-bit
# integer, so a row outside that range is not a valid row.
MINOR_MIN = -9223372036854775808
MINOR_MAX = 9223372036854775807

# The 3 letters a currency may use — ASCII upper-case, never anything locale-
# flavoured, exactly as the Rust example's `is_ascii_uppercase` allows.
CURRENCIES = "ABCDEFGHIJKLMNOPQRSTUVWXYZ"

# The digits a date or amount may use — ASCII digits, never the whole Unicode
# decimal repertoire `str.isdigit` accepts.
DIGITS = "0123456789"


class PluginGone(Exception):
    """The core closed the answer pipe: nothing is listening any more, so the
    plugin's own loop ends the way a write error ends the Rust example."""


# The singleton raised for [`send`]'s failed answer line: the core is gone.
PIPE_GONE = PluginGone()


def send(obj):
    """Print one compact answer line on stdout and flush it at once.

    `sort_keys=True` is what the core's own writer does (`serde_json` writes the
    keys of an object in lexicographic order), and the compact separators plus
    `ensure_ascii=False` keep the bytes of the Rust example and of this example
    the same."""
    try:
        sys.stdout.write(
            json.dumps(obj, sort_keys=True, separators=(",", ":"), ensure_ascii=False)
            + "\n"
        )
        sys.stdout.flush()
    except BrokenPipeError:
        # The core is gone; there is nothing left to answer.
        raise PIPE_GONE


def error_line(code, text):
    """The `error` answer line of the pinned shape
    `{"v":1,"event":"error","plugin":...,"code":...,"text":...}`
    (`plugin-protocol.md`, the error example). `code` and `text` are the
    caller's; the plugin's own name goes in the `plugin` slot."""
    return {
        "v": PROTOCOL,
        "event": "error",
        "plugin": PLUGIN,
        "code": code,
        "text": text,
    }


def probe_line(supported, kind=None):
    """The `probe` answer line `{"v":1,"event":"probe","name":...,"supported":
    ...}`, plus the optional `kind` slot only when one is given — the plugin
    never sends an empty `kind`."""
    answer = {
        "v": PROTOCOL,
        "event": "probe",
        "name": PLUGIN,
        "supported": supported,
    }
    if kind is not None:
        answer["kind"] = kind
    return answer


def end_line():
    """The `end` terminator of an `extract` answer, `{"v":1,"event":"end"}`."""
    return {"v": PROTOCOL, "event": "end"}


def transaction_line(row, source):
    """One `transactions` answer line of the wire shape of `plugin-protocol.md`
    ("Transactions on the wire"): `date`, `amount` as an INTEGER of minor units,
    `currency`, `description`, `counterparty`, `source`. Deliberately NO `id`
    field: the core computes the content-hash id, which is what the contract
    harness asserts."""
    return {
        "v": PROTOCOL,
        "event": "transactions",
        "date": row["date"],
        "amount": row["amount"],
        "currency": row["currency"],
        "description": row["description"],
        "counterparty": row["counterparty"],
        "source": source,
    }


def request_file(request):
    """The text of a request's `file` slot, `""` when the request carries no
    path-like `file` string. The path is carried as TEXT: the core writes the
    lossy text of its own path."""
    given = request.get("file")
    if not isinstance(given, str):
        return ""
    return given


def read_lossy(path):
    """The whole text of `path`, `None` when the file cannot be read at all.
    Undecodable bytes become the replacement character, the way the core hands a
    path over. Never raises: the probe contract forbids a failing probe."""
    try:
        with open(path, "rb") as held:
            return held.read().decode("utf-8", errors="replace")
    except OSError:
        return None


def first_line_is_statement(text):
    """True when the first non-empty line of `text` is exactly `MAGIC`, the one
    condition that makes a file a `simple-csv` statement."""
    for raw in text.split("\n"):
        line = raw.removesuffix("\r")
        if line == "":
            continue
        return line == MAGIC
    return False


def date_is_canonical(text):
    """True when `text` is a canonical `YYYY-MM-DD` calendar date — exactly the
    form the core's own date parser round-trips, so a row this plugin accepts is
    a row the core can store."""
    parts = text.split("-")
    if len(parts) != 3:
        return False
    if (len(parts[0]) != 4 or len(parts[1]) != 2 or len(parts[2]) != 2):
        return False
    for part in parts:
        if not all(ch in DIGITS for ch in part):
            return False
    year = int(parts[0])
    month = int(parts[1])
    day = int(parts[2])
    if month < 1 or month > 12:
        return False
    leap = (year % 4 == 0 and year % 100 != 0) or year % 400 == 0
    days = [31, 29 if leap else 28, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31]
    return day >= 1 and day <= days[month - 1]


def amount_of(text):
    """The signed integer minor-unit amount of one field, `None` when the field
    is not such an integer (no separators, no decimal point, and inside the
    64-bit range the core's `amount` carries)."""
    body = text[1:] if text[:1] in ("-", "+") else text
    if body == "" or not all(ch in DIGITS for ch in body):
        return None
    number = int(text)
    if number < MINOR_MIN or number > MINOR_MAX:
        return None
    return number


def currency_is_valid(text):
    """True when `text` names a currency the format allows: 3 ASCII upper-case
    letters."""
    return len(text) == 3 and all(ch in CURRENCIES for ch in text)


def row_of(line):
    """The typed row of one data line as a dict, `None` when the line breaks the
    format (wrong field count, non-integral amount, bad date, bad currency, or
    an empty description — `counterparty` may be empty)."""
    fields = line.split(";")
    if len(fields) != FIELDS:
        return None
    if not date_is_canonical(fields[0]):
        return None
    amount = amount_of(fields[1])
    if amount is None:
        return None
    if not currency_is_valid(fields[2]):
        return None
    if fields[3] == "":
        return None
    return {
        "date": fields[0],
        "amount": amount,
        "currency": fields[2],
        "description": fields[3],
        "counterparty": fields[4],
    }


def rows_of(text):
    """The data rows of an already-identified `simple-csv` statement, or
    `(None, LINE_NUMBER)` of the first data line that breaks the format — the
    number a `bad-row` answer names. A first line that is not the magic marker is
    not produced here (the magic check already ran, and `MAGIC` is the only
    requirement of the format's first line)."""
    rows = []
    expected = 1
    for number, raw in enumerate(text.split("\n"), 1):
        line = raw.removesuffix("\r")
        # The magic marker is a `#` line, so it is recognized BEFORE the
        # comment skip. An empty line and any other `#` comment carry no row of
        # their own; the number named by a `bad-row` answer is a LINE number of
        # the file, so it counts every line, empty ones included.
        if line == MAGIC:
            expected = 2
            continue
        if line == "" or line.startswith("#"):
            continue
        if expected == 2 and line == HEADER:
            expected = 3
            continue
        row = row_of(line)
        if row is None:
            return None, number
        rows.append(row)
        expected = 3
    return rows, 0


def reading_of(path):
    """How the candidate file reads: `False` for an unreadable file or one whose
    first non-empty line is not `MAGIC`, else `(rows, 0)` or `(None, number)` of
    the first bad data row."""
    text = read_lossy(path)
    if text is None:
        return False
    if not first_line_is_statement(text):
        return False
    return rows_of(text)


def answer_probe(request):
    """The answer to a `probe` request: `supported: true` and the pinned kind for
    a `simple-csv` statement, a plain decline for anything else. The probe NEVER
    answers an error line — the probe cannot fail."""
    given = request_file(request)
    text = read_lossy(given)
    if text is not None and first_line_is_statement(text):
        return [probe_line(True, KIND)]
    return [probe_line(False)]


def answer_extract(request):
    """The answer to an `extract` request: one `transactions` line per data row
    (`source` the BASENAME of the request's path) and then the `end` terminator;
    on a malformed data row exactly ONE `bad-row` error line and the terminator,
    with NO transactions."""
    given = request_file(request)
    source = os.path.basename(given)
    read = reading_of(given)
    if read is False:
        # The pinned code for a broken statement stays `bad-row`; only the text
        # says the file is not a statement at all, because the probe accepted it
        # and the file changed under us.
        return [
            error_line("bad-row", "%s: %s is not a phin-simple-statement file"
                       % (PLUGIN, given)),
            end_line(),
        ]
    rows, number = read
    if rows is None:
        return [
            error_line("bad-row", "%s: line %d is not a valid statement row"
                       % (PLUGIN, number)),
            end_line(),
        ]
    answers = [transaction_line(row, source) for row in rows]
    answers.append(end_line())
    return answers


def json_text(value):
    """The JSON text of a request slot that is not the string the format asks
    for — what the core's own writer prints of it, and what the Rust example's
    `Value::to_string()` prints: a string KEEPS its quotes, a number does not."""
    return json.dumps(value, ensure_ascii=False, separators=(",", ":"))


def answer_request(request):
    """Every answer line of one parsed request object, in the order they go out:
    one line for the version, `cmd`, and I/O refusals, many for an `extract`.

    An unknown `cmd` is the `unknown-command` error line and the plugin KEEPS
    RUNNING (`plugin-protocol.md`, "Versioning": an unknown `cmd` must be
    answered and survived). An absent `v` means `1`; any other version is the
    `unsupported-version` error line."""
    if "v" in request:
        version = request["v"]
        if isinstance(version, bool) or not isinstance(version, int):
            return [error_line("unsupported-version",
                               "unsupported version: %s" % json_text(version))]
        if version != PROTOCOL:
            return [error_line("unsupported-version",
                               "unsupported version: %d" % version)]
    if "cmd" in request:
        cmd = request["cmd"]
        if not isinstance(cmd, str):
            cmd = json_text(cmd)
    else:
        cmd = ""
    if cmd == "probe":
        return answer_probe(request)
    if cmd == "extract":
        return answer_extract(request)
    return [error_line("unknown-command", "unknown command: %s" % cmd)]


def main():
    """The plugin's whole life: read one request line at a time from stdin and
    answer it on stdout, flushing after every answer, until stdin ends.

    An empty or unparsable line is the `invalid-request` error line and the
    plugin keeps running; a closed stdout means the core is gone, which is the
    only other thing that ends the process besides its stdin closing."""
    for line in sys.stdin:
        text = line.rstrip("\r\n")
        try:
            request = json.loads(text)
        except ValueError:
            request = None
        if not isinstance(request, dict):
            try:
                send(error_line("invalid-request",
                                "%s: request is not one JSON object" % PLUGIN))
            except PluginGone:
                return 0
            continue
        answers = answer_request(request)
        try:
            for answer in answers:
                send(answer)
        except PluginGone:
            return 0
    return 0


sys.exit(main())
