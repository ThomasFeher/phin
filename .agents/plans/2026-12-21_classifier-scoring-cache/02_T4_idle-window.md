---
type: plan-task
title: Idle window survives a running command
id: T4
---
Plan: [02_plan.md](./02_plan.md)
# T4 - Idle window survives a running command

**Depends on:** - (independent of T1-T3)
**Provisional until:** -
**Size:** 2 code files + protocol doc + test file, ~100-200 LOC plus a test fixture; within budget.
**Why:** issue #20's last note — the shared idle window is also the client read deadline, and nothing re-arms it while a command runs, so a first-pass analyze on default config dies at 900 s (the test store had to set `core.idle_timeout = 7200`). User chose fix (c): running commands are not idle time.

**Current state (verified):**
- Protocol text to amend @ `doc/architecture/core-protocol.md:16` ("exits after an idle timeout ... default 900") and `:27-32` ("The idle window is ONE clock shared by all connections ... the read timeout of one connection is the remainder of the shared window, never a fresh window").
- Daemon: `DEFAULT_IDLE_SECONDS: i64 = 15*60` @ `transport.rs:234`; per-connection socket read timeout = remainder `whole_seconds_left` @ `transport.rs:1554-1563`, armed via `set_read_deadline` @ :1512-1524, used in the serve loop @ :1980-1993; `transport_cfg::idle_timeout_or_default` @ :424 (default 900); floor 1 s in `remaining_window_seconds` @ :1546-1552.
- Client: `StreamText { window_seconds, last_command }` created @ `transport.rs:1313-1323` after handshake widens the read timeout to the idle window (:1305-1311); every `read_text` re-arms to the remainder since `last_command` (:393-410), timeout ⇒ `TextRead::Done` + `timed_out` (:404-410); `last_command` refreshed only when a command line is read @ :491 (exact site UNVERIFIED line — implementer must read around :491 before changing); CLI loops until terminal event, no own timeout (`cli/src/session.rs:212-272`), idle seconds sourced at `:157-167`.
- A 30-min silent command therefore: client read dies at window end → `Outcome::Lost` (`session.rs:266-268`); daemon side: socket timeout fires between commands.
- Idle lifecycle tests to keep green: `core/tests/transport_lifecycle.rs:473` (handshake-only daemon exits on idle and removes lock), `:1265` (configured `core.idle_timeout` ends the child at that length).

**Already done / do not redo:** handshake 5 s and spawn 5 s constants (`HANDSHAKE_TIMEOUT_SECONDS` @ :1570, `DEFAULT_SPAWN_WAIT_SECONDS` @ :823) stay; the shared-window idea stays (one clock, remainder arming); do not invent a heartbeat/keepalive event (none exists in the protocol vocabulary, scout S6).

**Files:**
- Modify: `core/src/technical/transport.rs` (daemon serve loop clock re-arm; client `StreamText` in-flight read policy).
- Modify: `doc/architecture/core-protocol.md` (lines 16, 27-32 semantics).
- Modify: `core/tests/transport_lifecycle.rs` (new tests; keep :473/:1265 green).
- Modify (fixture): the analysis-plugin test mechanism used by `core/tests/plugin_contract.rs` / the `plugins/analysis-rust` member — add a sleeping variant (implementer locates the exact wiring; UNVERIFIED mechanism location).
- Read first: `transport.rs` around :234, 1305-1323, 1512-1563, 1980-1993, and the client `StreamText` write/read pair around :387-491; `plugin_contract.rs` plugin-fixture wiring.

**Interfaces:**
- Consumes: existing `remaining_window_seconds`, `set_read_deadline`, `whole_seconds_left`, `TextRead` (unchanged signatures).
- Produces: semantics — daemon shared-window start updates at (a) command received, (b) terminal event sent for that command; client read deadline while a command is in flight = none (blocking), else unchanged. No new public names required; if a helper emerges (`fn window_start_for(...)`) keep it private.

**Implementation brief:**
1. Daemon: wherever the serve loop currently computes the socket remainder before a read, the clock's "last activity" must be refreshed when a command line has been READ **and** after the command's terminal event (`result`/`error`/`cancelled`) has been written — a long run no longer consumes the window because the window is restarted at completion. Between the two, nothing times out (the daemon is not blocked in a socket read while it runs the command).
2. Client `StreamText`: track in-flight (true after a command line is written, cleared on a terminal event). `read_text` while in flight: block without a deadline; peer close still yields `TextRead::Done` (dead-daemon detection, decision 14). While not in flight: today's remainder logic unchanged, `last_command` refresh moves to the write side (the moment the command goes out).
3. `core-protocol.md` rewrite of the two passages (keep the shared-window sentence): the idle window counts time **without commands**; a running command is not idle time — the window restarts when a command starts and when it completes. The read timeout of a connection is the remainder measured from that restart; the interface blocks, not timing out, while its command is in flight. Update `:16`'s sentence to mention the same.
4. Keep `data-files.md:193-195` ("absent means 900") — semantics pointer to `core-protocol.md` already there; adjust only if wording contradicts.
5. Tests:
   - `transport_lifecycle.rs` new: store with `core.idle_timeout = 2` and an `analysis_plugins` entry pointing at a test analysis plugin that sleeps 5 s then returns one table; send `analyze`; assert the terminal `result` arrives (not a timeout/Lost), then assert the daemon child exits ~2 s later and removes `state/core.lock` (same style as :473).
   - Existing `:473` and `:1265` pass unchanged (no-command idleness still ends the daemon).
   - A unit test in `transport.rs` for the window helper: after a command completes, the full window is available again (remainder math with the new clock rule).
6. Doc comments in `transport.rs` (serve loop, `StreamText`) updated to the new voice; `cli/src/session.rs:106-111` comment if it states the old rule.

**Pinned decisions:** 8 (option c with start+completion re-arm), 14 (in-flight blocking read; TCP close = liveness; no heartbeat event).
**Edge cases / failure modes:** daemon killed mid-command ⇒ client blocks until the OS closes the socket → `TextRead::Done` (assert in the test if feasible, else note as manual check); `cancelled` (client sends `cancel`?) — terminal-event refresh applies to `error`/`cancelled` too; multi-connection: one connection's running command keeps the shared window for all (that is the documented shared clock); never re-arm at handshake (5 s bounds untouched).
**Tests / acceptance criteria:** the sleeping-plugin test above (exact assertions: terminal `result` event received; child gone + lock removed within ~2 s after result; `analyze` name registered in `analysis_plugins` phin.toml key); `:473`/`:1265` green; window-helper unit assertion spelled in the test.
**Success check:** `cargo test --workspace` green.
**Review focus:** the window must NOT re-arm while the interface merely sits idle between commands (daemon exits on idleness — `:1265` pins this); the client change must not deadlock when the daemon answers instantly (in-flight flag cleared by `result`/`error`/`cancelled` in every path); protocol doc and code must state the same rule.
**Out of scope:** idle value default unchanged (900); no progress-event changes; no new event types; no plugin protocol changes beyond the sleeping test fixture.
**References:** `transport.rs:234,1305-1323,1512-1563,1980-1993`; `core-protocol.md:16,27-32`; `transport_lifecycle.rs:473,1265`; scout S6 (no heartbeat exists).
