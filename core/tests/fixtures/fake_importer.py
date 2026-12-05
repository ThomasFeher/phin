#!/usr/bin/env python3
"""Test-only fake plugin importer for plan item 4.4b (T5).

A JSON-Lines plugin per `doc/architecture/plugin-protocol.md`: it reads one
request object per line on stdin and answers on stdout. The BEHAVIOR comes from
argv[1] so this ONE fixture serves every ExecImporter test:

  probe-false <marker-file>
        answers `{"supported": false}` to every probe and then reads forever;
        it writes <marker-file> ONLY if it ever receives an `extract` request,
        which is the marker mechanism `fake_plugin_probe_false_never_extracts`
        asserts on (the file must never appear).
  exit-after-probe
        answers a supported probe, writes one line to stderr, and exits 1
        without waiting for the extract request.
  sleep-after-probe
        answers a supported probe, then sleeps 30 s without answering the
        extract request; the host's timeout must kill it (the sleep is long so
        a killed child cannot answer late; the core's bound, not this sleep,
        bounds the test — a too-short core timeout leaves the sleep running and
        the kill catches it).
  transactions
        answers a supported probe, then — on the extract request — emits two
        `transactions` lines (the first carries a bogus `"id":"deadbeef"` the
        core must discard, planning decision 16) and the `end` terminator.
  annotation
        answers a supported probe (kind `annotating`), then — on the extract
        request — emits one `annotation` line and the `end` terminator that
        follows it. The core ACCEPTS that event for a non-`mbox` file and stores
        the annotation PENDING: the confidence is forced to `0.4` whatever the
        line says, and the id is recomputed with the mail formula (planning
        decision D8 of Phase 7).
  probe-no-kind
        answers a supported probe WITHOUT the optional `kind` field, then
        answers the extract request with one `transactions` line whose
        `description` reports the `kind` the request carried (or `<none>` when
        it carried none) and the `end` terminator — the fixture that lets a
        test pin which `kind` the core sends when the plugin named none.
  grandchild-holds-stdout
        answers a supported probe, starts a GRANDCHILD that INHERITS this
        plugin's stdout (its stdin/stderr go to /dev/null), and exits 0 right
        away. The core's stdout reader thread therefore never sees EOF, ever,
        and reaping the child must not wait for it — that is the scenario the
        bounded `PluginChild::reap` join exists for.
  chatty-stderr
        answers a supported probe, then — on the extract request — writes
        ~200 KB (more than an OS pipe buffer) to stderr BEFORE answering with
        one `transactions` line and the `end` terminator. The core must pump
        stderr concurrently (issue #3) so this plugin is NOT reported as a
        timed out child.
  huge-stderr
        answers a supported probe, then writes 400 KB to stderr and exits 1
        WITHOUT answering the extract request; the core's bounded stderr
        buffer must name the loss ("bytes of stderr dropped") on the typed
        failure (issue #3).
  slow-lines
        answers a supported probe, then — on the extract request — emits one
        valid `transactions` line every 0.9 s and the `end` terminator only
        after 10 s; the core's ONE total timeout budget (issue #4) must end
        the run at the configured window instead of starting a fresh window
        per read, so a plugin that dribbles lines forever is cut off.
  never-reads-stdin
        reads NOTHING from stdin (no probe request, no extract request) and
        exits 0 after 2 s; the core's request pipe is stuffed with a request
        line LARGER than the OS pipe buffer, which must neither hang the core
        nor leave an unreaped child (issue #3's writer-thread acceptance).

The plugin name it reports in probe responses is `fake-importer`; the host's
configured importer name is the configured path string, not this value.

Started as `python3 fake_importer.py <mode> [marker]`, which is how the core
spawns it (the shebang is never relied on; the fixture is not executable).
"""

import json
import subprocess
import sys
import time


def send(obj):
    sys.stdout.write(json.dumps(obj, separators=(",", ":")) + "\n")
    sys.stdout.flush()


def main():
    if len(sys.argv) < 2:
        sys.stderr.write("fake_importer: no mode given\n")
        return 2
    mode = sys.argv[1]
    marker = sys.argv[2] if len(sys.argv) > 2 else ""

    if mode == "sleep-after-probe":
        # Read the probe request, answer it, then go silent for half a minute.
        for line in sys.stdin:
            request = json.loads(line)
            if request.get("cmd") == "probe":
                send({"v": 1, "event": "probe", "supported": True,
                      "kind": "sleepy", "name": "fake-importer"})
                time.sleep(30)
            else:
                send({"v": 1, "event": "error", "plugin": "fake-importer",
                      "code": "bad-sequence", "text": "expected probe"})
        return 0

    if mode == "exit-after-probe":
        for line in sys.stdin:
            request = json.loads(line)
            if request.get("cmd") == "probe":
                send({"v": 1, "event": "probe", "supported": True,
                      "kind": "dying", "name": "fake-importer"})
                sys.stderr.write("fake importer is leaving early\n")
                sys.stderr.flush()
                return 1
            send({"v": 1, "event": "error", "plugin": "fake-importer",
                  "code": "bad-sequence", "text": "expected probe"})
        return 0

    if mode == "transactions":
        for line in sys.stdin:
            request = json.loads(line)
            if request.get("cmd") == "probe":
                send({"v": 1, "event": "probe", "supported": True,
                      "kind": "bank_x", "name": "fake-importer"})
            elif request.get("cmd") == "extract":
                send({"v": 1, "event": "transactions", "id": "deadbeef",
                      "date": "2024-01-03", "amount": -3999, "currency": "EUR",
                      "description": "REWE MARKT 12",
                      "counterparty": "REWE MARKET", "source": "statement.pdf"})
                send({"v": 1, "event": "transactions",
                      "date": "2024-01-09", "amount": -5990, "currency": "EUR",
                      "description": "DINNER ZUR LEITZ",
                      "counterparty": "ZUR LEITZ", "source": "statement.pdf"})
                send({"v": 1, "event": "end"})
            else:
                send({"v": 1, "event": "error", "plugin": "fake-importer",
                      "code": "bad-sequence", "text": "expected probe"})
        return 0

    if mode == "annotation":
        for line in sys.stdin:
            request = json.loads(line)
            if request.get("cmd") == "probe":
                send({"v": 1, "event": "probe", "supported": True,
                      "kind": "annotating", "name": "fake-importer"})
            elif request.get("cmd") == "extract":
                # The annotation variant of `plugin-protocol.md`: an importer of
                # a NON-`mbox` file emits annotation objects instead of (or
                # alongside) transactions. The core accepts the event and stores
                # the row pending — confidence forced to `0.4`, the id
                # recomputed with the mail formula (Phase-7 decision D8).
                send({"v": 1, "event": "annotation",
                      "text": "PayPal payment to a fake counterparty",
                      "items": ["1x book, 1x ebook"],
                      "source": "mail_paypal.mbox", "confidence": 0.9})
                send({"v": 1, "event": "end"})
            else:
                send({"v": 1, "event": "error", "plugin": "fake-importer",
                      "code": "bad-sequence", "text": "expected probe"})
        return 0

    if mode == "probe-no-kind":
        for line in sys.stdin:
            request = json.loads(line)
            if request.get("cmd") == "probe":
                # Deliberately NO `kind` field: it is optional on the wire.
                send({"v": 1, "event": "probe", "supported": True,
                      "name": "fake-importer"})
            elif request.get("cmd") == "extract":
                # Report what the extract request asked for, in the only field
                # this line carries text in.
                send({"v": 1, "event": "transactions",
                      "date": "2024-01-03", "amount": -3999, "currency": "EUR",
                      "description": "kind=[%s]"
                      % request.get("kind", "<none>"),
                      "counterparty": "KIND ECHO", "source": "statement.pdf"})
                send({"v": 1, "event": "end"})
            else:
                send({"v": 1, "event": "error", "plugin": "fake-importer",
                      "code": "bad-sequence", "text": "expected probe"})
        return 0

    if mode == "grandchild-holds-stdout":
        for line in sys.stdin:
            request = json.loads(line)
            if request.get("cmd") == "probe":
                send({"v": 1, "event": "probe", "supported": True,
                      "kind": "leaky", "name": "fake-importer"})
                # The leak: a grandchild inherits OUR stdout, so the pipe stays
                # open past our own death and the core's reader thread never
                # reads EOF. Its own stdin/stderr go nowhere, so it never keeps
                # the request or error pipe open either.
                subprocess.Popen(
                    [sys.executable, "-c", "import time; time.sleep(5)"],
                    stdin=subprocess.DEVNULL,
                    stdout=sys.stdout,
                    stderr=subprocess.DEVNULL)
                # Exit at once; the core's next thing is the extract request.
                return 0
        return 0

    if mode == "chatty-stderr":
        for line in sys.stdin:
            request = json.loads(line)
            if request.get("cmd") == "probe":
                send({"v": 1, "event": "probe", "supported": True,
                      "kind": "chatty", "name": "fake-importer"})
            elif request.get("cmd") == "extract":
                # ~200 KB of stderr, more than the OS pipe buffer: if the
                # core does not pump stderr while the plugin writes, the
                # child blocks HERE and the answer never arrives (issue #3).
                noise = "chatter " + ("x" * 60) + "\n"
                for _ in range(3000):
                    sys.stderr.write(noise)
                sys.stderr.flush()
                send({"v": 1, "event": "transactions",
                      "date": "2024-01-03", "amount": -3999, "currency": "EUR",
                      "description": "SURVIVED THE CHAT", "source": "statement.pdf"})
                send({"v": 1, "event": "end"})
            else:
                send({"v": 1, "event": "error", "plugin": "fake-importer",
                      "code": "bad-sequence", "text": "expected probe"})
        return 0

    if mode == "huge-stderr":
        for line in sys.stdin:
            request = json.loads(line)
            if request.get("cmd") == "probe":
                send({"v": 1, "event": "probe", "supported": True,
                      "kind": "huge", "name": "fake-importer"})
                # 400 KB past the core's bounded buffer, then a failing exit:
                # the core must NAME the lost bytes on the typed failure.
                chunk = "e" * 1023 + "\n"  # 1024 bytes
                for _ in range(40):
                    sys.stderr.write(chunk * 10)
                sys.stderr.flush()
                return 1
            send({"v": 1, "event": "error", "plugin": "fake-importer",
                  "code": "bad-sequence", "text": "expected probe"})
        return 0

    if mode == "slow-lines":
        for line in sys.stdin:
            request = json.loads(line)
            if request.get("cmd") == "probe":
                send({"v": 1, "event": "probe", "supported": True,
                      "kind": "slow", "name": "fake-importer"})
            elif request.get("cmd") == "extract":
                # One valid line per 0.9 s — just under a 2 s window — and the
                # terminator only after 10 s: a per-read window would never
                # end this run, the whole conversation needs ONE budget.
                stop = time.monotonic() + 10.0
                while time.monotonic() < stop:
                    send({"v": 1, "event": "transactions",
                          "date": "2024-01-03", "amount": -3999,
                          "currency": "EUR", "description": "SLOW LINE",
                          "counterparty": "SLOW PLUG", "source": "statement.pdf"})
                    time.sleep(0.9)
                send({"v": 1, "event": "end"})
            else:
                send({"v": 1, "event": "error", "plugin": "fake-importer",
                      "code": "bad-sequence", "text": "expected probe"})
        return 0

    if mode == "never-reads-stdin":
        # The writer-thread scenario: a request line bigger than the OS pipe
        # buffer arrives and NOTHING here consumes it. Sleep, then leave — the
        # core's write fails with the child's death instead of blocking a
        # thread of the run forever.
        time.sleep(2)
        return 0

    if mode == "probe-false":
        if marker == "":
            sys.stderr.write("fake_importer: probe-false needs a marker file\n")
            return 2
        for line in sys.stdin:
            request = json.loads(line)
            if request.get("cmd") == "probe":
                send({"v": 1, "event": "probe", "supported": False})
            elif request.get("cmd") == "extract":
                # The marker is the whole point of this mode: reaching it means
                # the core extracted from a plugin that never supported.
                with open(marker, "w") as held:
                    held.write("extract requested\n")
                send({"v": 1, "event": "error", "plugin": "fake-importer",
                      "code": "refused", "text": "extract refused"})
            else:
                send({"v": 1, "event": "error", "plugin": "fake-importer",
                      "code": "unknown-command",
                      "text": "unknown command: %s" % request.get("cmd")})
        return 0

    sys.stderr.write("fake_importer: unknown mode [%s]\n" % mode)
    return 2


sys.exit(main())
