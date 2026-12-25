---
type: plan-task
title: Streaming progress/log re-arms the daemon idle clock
id: T3
---
Plan: [03_plan.md](./03_plan.md)
# T3 - Streaming progress/log re-arms the daemon idle clock

**Depends on:** -
**Provisional until:** -
**Size:** 2-4 files, ~50-150 LOC.
**Why:** Spec: "streaming progress doubles as liveness" — explicit protocol amendment wanted. Today the daemon write side re-arms the idle window ONLY on inbound command + terminal event; `hello`/`progress`/`log` "touch NOTHING" (core/src/technical/transport.rs:644-649, `LatchSink::note_delivered_line` :650-671). A long streaming command is clocked from its start; only the in-flight untimed READ (since #20/T4, :463-468) keeps clients alive.

**Current state (verified):**
- `CommandClock { last_command: Instant, in_flight: bool }` transport.rs:311,326; `SharedClock = Rc<RefCell<_>>` :331; `DEFAULT_IDLE_SECONDS = 15*60` :237; floor 1 s in `remaining_window_seconds` :1723.
- Write side (:650-671): inbound command → `last_command=now; in_flight=true` (:664-666); terminal Outbound → re-arm + clear (:667-671); called ONLY after successful write+flush (:696). Daemon's `in_flight` never set (daemon never writes inbound commands).
- Read side already re-arms on ANY completed line (:567-570) — the "progress doesn't re-arm" rule is write-side-only truth.
- Test pins: transport_lifecycle.rs:473 (handshake-only child idles out + lock removed); :990/:1251 (interleave stream shape `progress|...|result`); :1265 (config-key exit); helper :1453 `in_flight_session_work` + test :1538 `a_command_running_past_the_idle_window_still_answers_and_the_daemon_idles_out_after_it` (fixture sleeps 5 s > idle 2, emits NO progress lines, exits ≤10 s after completion). In-process twins transport.rs:6001 (6a read-deadline), :6059 (6b accept exit), :6120 (6c IdleTimeout arm). Adjacent: :6354 arrival never extends; :6429 silent session consumes window; :6496 remainder math as VALUE (issue #11); :6607 command restarts window; :6679 floor 1 s; :6748 full window after completion; :5856 default 15 min; :6920/:6989/:7056 key/flag precedence.
- **No test currently pins that progress does NOT re-arm** (doc-comment-only rule) — change is pin-light.
- Doc authority: doc/architecture/core-protocol.md `## Transport` :8+ idle wording ("the long silent middle of a command consumes nothing"; "15 minutes WITHOUT commands" phrasing appears in docs/tests quoting it).

**Already done / do not redo:** #20/T4 untimed in-flight reads (transport.rs:463-468) — keep; the accept-loop session-silent accounting (:2418-2430) — keep semantics, they operate between sessions.

**Files:**
- Modify: core/src/technical/transport.rs — `LatchSink::note_delivered_line` (:650-671): outbound `progress`/`log` decoded event while `in_flight` ⇒ `last_command = now` (D6-B, answered); update module doc :644-649.
- Modify: doc/architecture/core-protocol.md — Transport idle/liveness row: "without commands" → "without commands or streamed events" (wording frozen by D12-A + D6-B).
- Tests: new in-process twin (next to :6001/:6059/:6120) + (WITHDRAWN, see brief step 5 amendment) ~~a lifecycle test in core/tests/transport_lifecycle.rs (extend the :1453 fixture helper to optionally STREAM progress lines: sleep-with-progress variant of the fake plugin `core/tests/fixtures/fake_analysis.py`)~~.

**Interfaces:**
- Consumes: decoded Outbound events at the sink (existing decode in note_delivered_line).
- Produces: no public signature changes; behavior + doc contract change only. `is_terminal_event` (:350) untouched.

**Implementation brief (gate-finalized per D6-B):**
1. In note_delivered_line, add arm: decoded Outbound `Progress`/`Log` while `in_flight == true` → `last_command = now` (do NOT clear in_flight, do NOT count as commands_read).
2. Update the doc comment block :644-649 to state the new rule.
3. Update core-protocol.md Transport prose (idle row) to the amended rule; keep everything else.
4. New in-process test: connection sends one command whose work writes progress lines across the idle boundary ⇒ session survives and terminal event arrives; AFTER completion with no further activity, daemon idles out within the window (mirrors :1538 but with streaming). Pin DERIVED values not wall clock (issue #11 rule).
5. ~~Lifecycle twin: child daemon, `--idle-timeout=2`, fixture emitting progress lines every ~0.5 s during a 5 s sleep: child must NOT exit mid-command; exits ≤ ~10 s after result. Reuse existing `free_port`/scratch conventions.~~ **WITHDRAWN at implementation (evidence, dev-t3):** (a) the analysis-plugin host (`analysis_host.rs` read loop) accepts ONLY `table`/`end`/`error` — a fake plugin "sleep-with-progress" line would be an invalid-line, breaking the premise; (b) the daemon-side clock's `in_flight` is NEVER set in production (only set via inbound-command decode which the daemon never writes) and the interface-side sink never writes progress/log — so no child-daemon lifecycle test can pin the new arm. Direct clock-level pin (in-process) + session twin are the exerciseable pins; mutation-verified. Optional future live-streaming pin: sleep-with-slow-files variant on fake_importer.py (import per-file progress crossing a 2 s window) — sized as its own task if ever wanted.
6. Verify existing pins :1538 (no-progress fixture), :6429, :6496, :6607, :6679, :6748 still green unchanged.

**Pinned decisions:** D6-B (answered: in-flight streaming re-arm only), D12-A (answered: doc amendment recorded at freeze).

**Edge cases / failure modes:**
- progress after terminal event (illegal per writer) — must not re-arm again (sink decode order makes it unreachable; assert via existing terminal latch).
- Broken sink latch path: note only after successful write+flush (:696) — unchanged.
- hello / handshake events: NOT activity (keep :473 handshake-only exit green).
- Inbound read side (:567) stays as-is — double re-arm is same-value harmless.

**Tests / acceptance criteria:**
- New in-process twin green (survives idle window via progress; idles out post-completion).
- ~~New lifecycle test green (exit code 0, lock removed after idle).~~ (withdrawn — see step 5 amendment)
- `cargo test -p core` serially: all existing idle pins green UNCHANGED.

**Success check:** `cargo test -p core` (serially) green + `cargo fmt --all -- --check`.

**Review focus:** the re-arm must not set commands_read (would change SessionSilence Restarted vs Silent accounting at :2253-2268); no in_flight corruption; doc test-example markers untouched here.

**Out of scope:** new heartbeat/ping events (D6-C not chosen), client-side changes, cancel.

**References:** 01_research.md §Idle clock; transport.rs:311-671; transport_lifecycle.rs:473,:990,:1251,:1265,:1453,:1538.
