# T15: Transport must decode WHOLE LINES, not raw bytes (UTF-8 split bug)

Plan run: `2026-12-15_gui-missing-categories` — fourth follow-up, surfaced by
T14's real-store acceptance probe. Pre-existing defect (transport predates
this plan); T14 merely became the first feature to put NON-ASCII text on the
wire (GLS warnings, e.g. `Kontoführungsgebühr`).

## The defect (reproduced 4/4)

`transport::StreamText::read_text` (core/src/technical/transport.rs) reads the
socket **one byte at a time** and calls `String::from_utf8` per byte: any
multi-byte UTF-8 character split across the byte-by-byte reads fails with
`the peer sent bytes that are not UTF-8` — the session dies with exit 1 even
though the store operation completed. Bank A/B fixtures are pure ASCII, so
this never fired before.

## Fix (pinned)

- Accumulate RAW BYTES until the newline (the protocol is strictly one line
  per frame — `proto::codec` guarantees no embedded newlines), then decode
  the complete line (minus newline terminator) with `String::from_utf8`.
  Malformed UTF-8 inside a complete line keeps the SAME typed error and text
  as today (the refusal is about the LINE now, not a byte) — error taxonomy
  unchanged.
- Partial-line deadline semantics unchanged (read timeout applies to the
  accumulation as today).
- grep for any OTHER per-byte `from_utf8` sites (pipe path, cli/gui session
  readers) and fix them the same way; report what exists.

## Tests

- Unit test over a byte stream containing a multi-byte char in a line
  (e.g. `ö` = two bytes) — read_answer/text paths decode cleanly.
- Real-socket regression: fake daemon writes a `log` event with German umlaut
  text; interface reads it end-to-end (this is the regression the GLS probe
  exposed).
- Keep all existing transport tests green.

## Acceptance beyond tests (orchestrator)

Re-run the real-store probe: import one real GLS PDF into a /tmp scratch store
→ `added=74` AND exit 0.

## Do not

- No wire-format change, no protocol version change, no proto changes unless
  a shared reader lives there.
