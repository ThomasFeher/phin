#!/usr/bin/env python3
"""Test-only fake analysis plugin for plan item 5.5 (T10).

A JSON-Lines analysis plugin per `doc/architecture/plugin-protocol.md`: it
reads one `analyse` request object per line on stdin and answers on stdout.
There is NO `probe` step for analyses (planning decision 22), so every mode
simply answers the request it is given. The BEHAVIOR comes from argv[1], so this
ONE fixture serves every `run_plugin_analyses` test:

  biggest-spendings
        answers EVERY analyse request it receives: for the name
        `biggest-spendings` it re-emits the three biggest expenses of the year
        the request named (magnitude descending, then date, then description —
        the built-in order, except for the final `id` tie-break, which the WIRE
        does not carry: `plugin-protocol.md` fixes that `id` is not sent, and
        the fixture store's three biggest spendings are UNIQUE in magnitude, so
        that tie-break never decides one of them), then the `end` terminator.
        Any OTHER name is declined silently: `end` and no table.
        The table carries `column_types` — the amended doc example's shape.
  error-after-request
        answers the FIRST analyse request with the protocol's `error` event
        naming the plugin, then exits; the core turns that into ONE warning.
  exit-after-request
        writes one line to stderr and exits 1 WITHOUT answering the request the
        core just wrote; the core reports the child, its stderr and its status.
  no-answer
        reads one request and then sleeps 30 s without answering; the core's
        ONE total timeout budget (issue #4) must kill it. The sleep is long so
        a killed child cannot answer late; the core's window, not this sleep,
        bounds the test.
  no-column-types
        answers with a `table` line that carries NO `column_types` — the
        user-decision D-D case the core must infer its way: columns `date`,
        `description`, `amount` become date, text, money.
  probe-answer
        answers the analyse request with an importer `probe` event, which is
        NOT part of this contract: the core must refuse it by name ("{name} is
        not an analysis plugin: it answered probe") instead of reading it as a
        table.

The plugin name it reports in its own events is `fake-analysis`; the core's
configured plugin name is the configured `analysis_plugins` path string, not
this value.

Started as `python3 fake_analysis.py <mode>`, which is how the core spawns it
(the shebang is never relied on; the fixture is not executable).
"""

import json
import sys
import time


def send(obj):
    sys.stdout.write(json.dumps(obj, separators=(",", ":")) + "\n")
    sys.stdout.flush()


def belongs_to_year(date, year):
    """The request's `year` filter, matching `analyse_categories::belongs_to_year`:
    `None` means the whole dataset, otherwise the four-digit year prefix of the
    canonical `YYYY-MM-DD` date has to be followed by the `-`."""
    if year is None:
        return True
    return date.startswith("%04d-" % year)


def biggest_spendings(request):
    """The `biggest-spendings` answer: the three largest expenses of the
    requested year, as the core's own `analyse_stats::biggest_spendings` builds
    them — same table name, same columns, same order, amounts as INTEGER minor
    units straight out of the request (never re-scaled)."""
    year = request.get("year")
    spendings = []
    for transaction in request.get("transactions", []):
        amount = transaction["amount"]
        if amount >= 0:
            continue
        if not belongs_to_year(transaction["date"], year):
            continue
        spendings.append(transaction)
    spendings.sort(key=lambda t: (-abs(t["amount"]), t["date"], t["description"]))
    suffix = "" if year is None else " %d" % year
    return {
        "v": 1,
        "event": "table",
        "name": "biggest spendings%s" % suffix,
        "columns": ["date", "description", "amount"],
        "column_types": ["date", "text", "money"],
        "rows": [[t["date"], t["description"], t["amount"]] for t in spendings[:3]],
    }


def main():
    if len(sys.argv) < 2:
        sys.stderr.write("fake_analysis: no mode given\n")
        return 2
    mode = sys.argv[1]

    for line in sys.stdin:
        request = json.loads(line)
        if request.get("cmd") != "analyse":
            send({"v": 1, "event": "error", "plugin": "fake-analysis",
                  "code": "unknown-command", "text": "this plugin speaks only analyse"})
            continue

        if mode == "biggest-spendings":
            if request.get("name") == "biggest-spendings":
                send(biggest_spendings(request))
            send({"v": 1, "event": "end"})
        elif mode == "error-after-request":
            send({"v": 1, "event": "error", "plugin": "fake-analysis",
                  "code": "plugin-failed", "text": "the fixture analysis cannot run"})
            return 0
        elif mode == "exit-after-request":
            sys.stderr.write("fake analysis is leaving early\n")
            sys.stderr.flush()
            return 1
        elif mode == "no-answer":
            time.sleep(30)
            return 0
        elif mode == "no-column-types":
            send({"v": 1, "event": "table", "name": "no column types",
                  "columns": ["date", "description", "amount"],
                  "rows": [["2024-01-24", "MEGA MART 04", -123456]]})
            send({"v": 1, "event": "end"})
        elif mode == "probe-answer":
            send({"v": 1, "event": "probe", "supported": True,
                  "kind": "bank_a", "name": "fake-analysis"})
            return 0
        else:
            sys.stderr.write("fake_analysis: unknown mode %r\n" % mode)
            return 2
    return 0


if __name__ == "__main__":
    sys.exit(main())
