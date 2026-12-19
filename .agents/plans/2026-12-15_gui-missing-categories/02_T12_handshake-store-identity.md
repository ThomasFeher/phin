# T12: Store identity in the handshake (close the cross-store hijack)

Plan run: `2026-12-15_gui-missing-categories` — follow-up, user-approved.
Pre-existing gap surfaced by the user's product test: a STALE
`state/core.lock` (dead daemon) pointing at a port now occupied by a daemon of
ANOTHER store connects happily — the handshake echo proves the listener is
*A* phin daemon, not *this store's* — and commands silently analyze the wrong
store (observed live: the GUI/TUI showed empty tables from the wrong store).

Decisions I5 (decider: user, approved): the handshake answer line carries a
store-identity token; interfaces refuse on mismatch. `PROTOCOL_VERSION` stays
1 — the handshake is not a command table, and this workspace's builds already
refuse foreign builds at the handshake.

## Design (pinned)

- **Token text**: lowercase hex SHA-256 of the store directory path bytes —
  `std::fs::canonicalize(data_dir)` when it succeeds, else the absolute path
  as handed to the core (fresh/nonexistent store). Computed by CORE
  (`transport_cfg` or `transport`), NOT by `proto` (no new deps).
- **Wire**: the handshake ANSWER line gains a `store=<64hex>` token (the
  daemon reports its own identity; the interface's request stays as today).
  `proto/src/handshake.rs` parses/rejects it with the existing
  unknown-key/missing-key strictness of the line grammar.
- **Interface check** (`transport::open_session`): after the nonce echo is
  verified, the interface compares the answer's `store` token with its own
  expected token (same rule over its data dir). Echo mismatch → existing
  behavior unchanged. Store mismatch → a FINAL typed refusal naming the
  address and both tokens (hex), via a NEW `Attempt`/`SessionFailure` path
  that NEVER falls through to spawn (the address IS held by a live phin
  daemon). Missing `store` token on the answer (older daemon) → same refusal
  family, wording "reports no store identity".
- **Daemon side**: serve startup computes the token and includes it in every
  handshake answer.
- **Lock file**: UNCHANGED (`proto::handshake::LockRecord` untouched) —
  discovery stays; identity is proven on the wire.
- **Docs (same commit)**: `doc/architecture/core-protocol.md` Transport/
  handshake section: answer line carries `store=<hex>`, the token rule, and
  the "wrong store or no token → typed refusal, NEVER a second daemon/spawn"
  rule. `architecture.md` discovery wording if it mentions the handshake.

## Acceptance

- `proto::handshake` unit tests: answer line with/without `store` token,
  malformed token value, unknown key rejection; `check_handshake_answer`
  (or its successor) returns a distinct mismatch outcome.
- Transport lifecycle test in `core/tests/`: daemon for store A live; store
  B's lock written with A's address AND A's nonce (read A's lock file) →
  interface for B refuses with the wrong-store error, B's lock UNTOUCHED, no
  second daemon spawned.
- Existing transport tests keep passing (same-store handshakes now carry the
  token).
- `cargo test --workspace`, `cargo fmt --all -- --check`.

## Do not

- Do not change command tables, `LockRecord`, nonce minting, idle timeouts,
  or spawn/discovery rule structure.
- Do not touch `SessionFailure` matching in cli/gui/tui beyond what a new
  variant forces (report additions in 03_impl.md).
