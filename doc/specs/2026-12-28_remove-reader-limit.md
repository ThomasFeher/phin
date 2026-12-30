---
type: spec
title: Remove the transport reader limit (issue #27)
status: frozen
---

Promoted-from: .agents/plans/2026-12-28_remove-reader-limit/00_spec.md (local scratch; frozen original)

# Spec

## Request (verbatim)

User's request: "Github issue #27"

GitHub issue #27 (author: ThomasFeher, label: bug, state: OPEN), referenced by the request, verbatim:

## Summary

The wire protocol frames are newline-delimited JSON — **one frame per line** (`core-protocol.md`). The transport reader caps an unterminated line at `PENDING_MAX_BYTES = 65_536` bytes (`core/src/technical/transport.rs:257`, the drop check at `:541-551`) and DROPS THE CONNECTION when a peer streams more: `pending text exceeded 65536 bytes without a line end (65537 bytes)`.

Any result frame larger than 64 KiB is therefore lost: the interface never receives the payload, and the connection dies with the reason above. `list-unclassified` answers ALL unclassified transactions in ONE result table (`core-protocol.md`, `core-event-result-list-unclassified`), and real bank-statement descriptions are long (150–300 chars), so a store with a few hundred unclassified transactions trips the cap — the command fails exactly when it is needed most.

## Symptoms

* **CLI**: `phin-cli --data-dir=<store> list-unclassified` exits 1 with `phin: pending text exceeded 65536 bytes without a line end (65537 bytes)`.
* **GUI** (the user-visible contradiction): `analyze categories` works — its table is small — and shows a large `unknown` row, but **assign categories** then shows "nothing unclassified". The entries are NOT classified: the listing simply never arrives. The chain:
  * the daemon writes the oversized result frame; the client's `StreamText` refuses it (`TextRead::Unreadable`);
  * `cli/src/session.rs` (`Client::run`) maps that to `Outcome::Lost(reason)`;
  * the GUI worker drops the client (`gui/src/main.rs`), the model's status becomes `lost: pending text exceeded …` (`UiModel::apply_outcome`) — the ONLY trace, no event-log line;
  * `assign.entries` was never filled, so the window renders "nothing unclassified" (`gui/src/view.rs`);
  * the batch's second command (`list-categories`) transparently re-opens a session and SUCCEEDS, so the window looks alive — category buttons beside an empty entry list.
* **All three interfaces are affected**: CLI, TUI and GUI share `cli::session::Client` → `core::technical::transport`.

## Repro (self-contained, no private data)

Generate a 400-row store with ~200-char descriptions and the classifier off (no model download):

```sh
mkdir -p /tmp/phin-repro/store && cd /tmp/phin-repro/store
python3 - <<'EOF'
desc = ("Kartenzahlung girocard PN:931 BEISPIELHAFTES GESCHAEFT rueckert strasse 123 "
        "12345 Musterstadt DE 03.01.2025 um 08:38:01 Uhr 56033274/375062/ECTL/ "
        "43060967/1146286800/0/1228 Referenz 123456")
lines = ["%010x;2025-01-%02d;-%d;EUR;%s;;repro.pdf"
         % (0xabc0000 + i, (i % 28) + 1, 1000 + i, desc) for i in range(400)]
open("transactions.csv", "w").write("\n".join(lines) + "\n")
EOF
cat > phin.toml <<'EOF'
[classifier]
model = ""
threshold = 0.4

[core]
port = 47998
EOF
phin-cli --data-dir=/tmp/phin-issue-repro/store list-unclassified
```

**Expected**: the full listing, exit 0.
**Actual**: `phin: pending text exceeded 65536 bytes without a line end (65537 bytes)`, exit 1.

Measured facts (same build): the 400-row store produces a **93,827-byte** result frame (400 rows); the identical store trimmed to 100 rows (~23 KiB) succeeds — the frame size is the trigger. A store with ~1000 unclassified transactions and ~180-char descriptions lands around 230 KiB.

## Root cause

* `PENDING_MAX_BYTES` is a resource limit of the transport, NOT a protocol rule — the module doc itself records it as "an invented limit, recorded; the docs fix no maximum line length" (`transport.rs`, "The pending line is bounded here" bullet).
* `proto::codec::Framing.partial` is unbounded BY DESIGN ("the codec stays pure"); the cap lives only in `StreamText::read_text` (`transport.rs:541-551`).
* `core-protocol.md` fixes no maximum frame size, and `list-unclassified` is specified to return every unclassified transaction in one result — the protocol implicitly allows arbitrarily large frames; the transport silently enforces a smaller one.
* The cap bites on the CLIENT side reading the daemon's event stream (result frames). The daemon side reads command lines (short), so the asymmetry went unnoticed: progress frames stream fine, only the terminal frame dies — which is why long-running commands look like they hang and then lose the result (#21 territory).

## Fix direction (decided): remove the reader limit

Remove `PENDING_MAX_BYTES` and the drop check in `StreamText::read_text`, so the pending buffer grows to the peer's largest legitimate frame:

* In practice the buffer is bounded by what the peer legitimately sends: commands are short lines, and event frames are produced by the daemon itself.
* The transport is loopback-only and handshake-gated (nonce from the lock file), so a remote attacker cannot feed it unbounded data; a local misbehaving process can already reach the data directory directly.
* The two tests that pin the cap byte-exactly must go or be rewritten for the unbounded behaviour:
  * `a_peer_just_under_the_pending_limit_with_no_line_end_ends_as_the_half_line_flush_never_a_complaint` (`transport.rs:4681`)
  * `the_pending_limit_refuses_a_peer_streaming_without_a_line_end_and_the_buffer_never_grows` (`transport.rs:4756`)
* Update the transport module doc ("The pending line is bounded here" bullet and the "Reads stay ONE BYTE AT A TIME … two pinned PENDING_MAX_BYTES tests" paragraph) and every `PENDING_MAX_BYTES` reference.

Alternatives NOT chosen: chunking the list payload into per-item frames (changes the protocol wire shape — `core-protocol.md` plus all three interfaces) or merely raising the cap (moves the boundary, does not remove the failure class).

## Related

* #24 — same defect, repro tied to a private store; superseded by this issue.
* #21 — progress for long-running commands: the scoring/tree progress lines stream fine; only the terminal result frame dies here.
## Goal

Make the transport deliver result frames of any legitimate size instead of dropping the connection at 64 KiB, so `list-unclassified` (and every other command) works on larger stores across all three interfaces — in the issue's terms: "the pending buffer grows to the peer's largest legitimate frame", and the repro's expected outcome is "the full listing, exit 0".

## Desired behavior

- A result frame larger than 64 KiB (e.g. `list-unclassified` on a store with a few hundred unclassified transactions, ~93 KiB per the issue's measurement) arrives intact; the connection is no longer dropped with `pending text exceeded 65536 bytes without a line end (…)`.
- CLI: the issue's 400-row repro `phin-cli --data-dir=<store> list-unclassified` exits 0 with the full listing.
- GUI: "assign categories" shows the unclassified entries; the false "nothing unclassified" no longer appears when unclassified transactions exist (the listing arrives, `assign.entries` fills).
- The cap is removed at BOTH reader sites — `StreamText::read_text` (the issue's named site) and the handshake reader `read_answer_line` — and the shared constant `PENDING_MAX_BYTES` is gone entirely (user decision, Q1: "both").
- The pending buffer grows to the peer's largest legitimate frame; the transport stays loopback-only and handshake-gated (the issue's security envelope).
- The two cap-pinning tests are deleted, not rewritten (user decision, Q2: "delete").
- `doc/architecture/core-protocol.md`'s "Unknown input" bound paragraph is rewritten to state that frames/the pending buffer have no maximum size (user decision, Q3: "rewrite that paragraph").
- The transport module doc ("The pending line is bounded here" bullet; the "Reads stay ONE BYTE AT A TIME … two pinned PENDING_MAX_BYTES tests" paragraph) and every `PENDING_MAX_BYTES` reference are updated (issue mandate).

## Acceptance direction

- The issue's self-contained repro passes: 400-row store (~200-char descriptions, classifier off) → `phin-cli --data-dir=<store> list-unclassified` exits 0 with the full listing (result frame ~93,827 bytes).
- GUI: after analyzing a comparable store, the assign-categories window shows the unclassified entries instead of "nothing unclassified".
- `cargo fmt --all -- --check` is clean and `cargo test --workspace` passes (run serially, per AGENTS.md).
- User confirmed no additions to this set (Q4: "no").

## Non-goals

(User confirmed the following as out of scope, Q5: "confirmed")

- Chunking the list payload into per-item frames (changes the protocol wire shape — rejected by the issue).
- Merely raising the cap (moves the boundary, does not remove the failure class — rejected by the issue).
- GUI `lost:` visibility improvements (status-line-only, no event-log line — that is #21 territory).
- Editing historical mentions of the cap in past plan documents (`.agents/plans/2026-11-18*`, `2026-12-04*`, `2026-12-15*`, `2026-12-22*`, `2026-12-25*` records stay as written).
- Touching the UTF-8 decode granularity (T15, fixed in `460acfe` — `pending` is already `Vec<u8>`, decoded once per line).
- Reworking the `Lost`/`Ended` drop-client convention (still valid for other failures).

## Constraints & tradeoff priorities

- The cap is a resource limit of the transport, NOT a protocol rule (issue root cause; transport module doc `:138-142`: "an invented limit, recorded; the docs fix no maximum line length").
- Security envelope per the issue: the transport is loopback-only and handshake-gated (nonce from the lock file); a local misbehaving process can already reach the data directory directly — so an unbounded pending buffer is bounded in practice by what the peer legitimately sends.
- User tradeoff accepted at Q2 ("delete"): after the two cap tests are deleted, NO test pins the unbounded reader behaviour (the codec's `Framing.partial` unboundedness remains pinned at `proto/src/codec.rs:662-689`, but the transport-side behaviour is unpinned). The user chose deletion over rewriting despite this.
- Architecture-doc change is user-approved at Q3 (satisfies AGENTS.md "if changes are necessary ask the user" and `doc/implementation/plan.md:34-35` ground rule 7); ground rule 6 (`doc/implementation/plan.md:30-33`) requires the interface docs to be updated in the task that changes protocol behaviour — the `core-protocol.md` rewrite discharges that.
- Repo gates: rustfmt (default settings, edition 2024) with `cargo fmt --all -- --check` clean before committing; `cargo test --workspace` run serially, never two invocations at once; commit heading `fix(core): T<n>: <description>` ≤ 72 chars (AGENTS.md, machine-checked); plan documents committed with the implementation (AGENTS.md, last line).
- Priority from the issue: removing the failure class outranks preserving the boundary; no new protocol machinery is wanted.

## Initial scan (facts that shaped the interview)

Bounded pre-spec scan via 5 scout subagents (workflow `issue27-spec-scan`), verified against HEAD `7841552` (merge PR #26), clean working tree. Citations are scout-reported file:line.

- [scout S1] The cap is fully intact — introduced in `6d16e8f`, never removed/relaxed (`git log -S "PENDING_MAX_BYTES"`) — core/src/technical/transport.rs
- [scout S1] Constant `pub const PENDING_MAX_BYTES: usize = 65_536;` @ transport.rs:257 (doc :255-256: "a resource limit of THIS transport, not a protocol rule")
- [scout S1][S4] Enforcement site 1 — `StreamText::read_text`: drop check `if self.pending.len() > PENDING_MAX_BYTES` @ :541-551; message @ :548 `"pending text exceeded {PENDING_MAX_BYTES} bytes without a line end ({shown} bytes)"` → `interpret::TextRead::Unreadable` (the CLI error string originates solely here)
- [scout S1][S2][S4] Enforcement site 2 — handshake reader `read_answer_line` @ :1659-1661 → `AnswerLine::TooLong` (variant :1628-1630, enum doc :1612-1614) → `Attempt::PendingFull` (:833-835, wired :1488-1490) → `SessionFailure::NotAtEndpoint` "the peer streamed {seen} bytes without a line end" (:1055-1063). The issue text names only site 1 — the shared constant forces the scope decision (interview Q1)
- [scout S2][S5] Every `.rs` reference lives in transport.rs (:140, :162, :255-257, :378, :541-548, :833-835, :1055-1063, :1488-1490, :1613-1614, :1628-1630, :1659-1661, :4592-4595, :4683, :4760); ZERO in cli/gui/tui/proto sources, core/src/main.rs, AGENTS.md, README.md; `transport_cfg.rs` clean
- [scout S1] Module doc :138-142 "The pending line is bounded here. … [`PENDING_MAX_BYTES`] is this transport's own resource limit and exceeding it DROPS the connection … (an invented limit, recorded; the docs fix no maximum line length)"; :160-163 keeps reads ONE BYTE AT A TIME because "the two pinned [`PENDING_MAX_BYTES`] tests measure the limit byte-exactly" (T15 note)
- [scout S1][S2][S5] The two cap tests: `a_peer_just_under_the_pending_limit_with_no_line_end_ends_as_the_half_line_flush_never_a_complaint` @ :4681 (streams 61_440 bytes, no line end); `the_pending_limit_refuses_a_peer_streaming_without_a_line_end_and_the_buffer_never_grows` @ :4756 (streams 73_728 bytes, byte-exact `"65536"`/`"65537"` asserts). Mutation probe M8: changing 65_536→655_360 was CAUGHT by the high-side test — the tests genuinely pin the value (.agents/plans/2026-11-18_phase-3-core-protocol/02_impl.md:193)
- [scout S5] Reusable test harness (transport.rs-local): `StreamerSpec {host, port, bytes}` :4589-4597, `streamer_work` :4610-4656 (4 KiB writes of `"aaaaaaaa"`), `start_streaming_peer` :4658-4678, `reader_over` :4916-4930, `SplitLinePeerJob` :4846-4912; no shared test-utils crate (tests/src/lib.rs is a placeholder)
- [scout S3] doc/architecture/core-protocol.md:481-485 ("Unknown input", heading :473) is the ONLY size bound in any doc: "The still-unterminated input of one connection is bounded by **65 536 bytes** of text without a line end. … The bound is a resource limit of this transport, not a rule of the protocol." (spaced "65 536" — literal-digit greps miss it)
- [scout S3] No doc anywhere bounds result payload size: `list-unclassified` spec core-protocol.md:347-357 (one `result`, one `unclassified` table, header-only for empty years, never an error); framing non-configurable (:12); exactly one terminal event per command (:240-246); architecture.md / data-files.md / plugin-protocol.md have zero cap mentions
- [scout S4] Symptom chain confirmed link-by-link: `TextRead::Unreadable` → `Outcome::Lost(reason)` (cli/src/session.rs:269-271) → CLI `phin: {reason}` + exit 1 (cli/src/main.rs:220-224; pinned cli/src/session.rs:504, :561) / GUI worker drops client (gui/src/main.rs:213-218), status `lost: {reason}` (gui/src/model.rs:549-552; format pinned gui/tests/model_headless.rs:276-279) → `assign.entries` filled only from a received `"unclassified"` table (gui/src/model.rs:508) → "nothing unclassified" (gui/src/view.rs:280-283); TUI drops client likewise (tui/src/main.rs:163-171)
- [scout S4] Asymmetry confirmed: daemon reads command lines through the SAME `StreamText` (transport.rs:2218/:2280 → core/src/protocol/interpret.rs:331); clients read result frames via `Client::run` (cli/src/session.rs:213); handshake has its own reader/cap
- [scout S4] `proto::codec::Framing.partial` unbounded by design (proto/src/codec.rs:366-373, `feed` :395-399), unboundedness already pinned by test proto/src/codec.rs:662-689
- [scout S1] Do-not-redo: UTF-8 split-decode defect (T15) already fixed in `460acfe` — do not re-touch decode granularity; no third cap test exists (grep-verified)
- [scout S5] Conventions: transport tests are long lowercase sentence-names (`a_`/`an_`/`the_`); no changelog/ledger file — per-plan `.agents/plans/` docs are the de-facto record, committed with the implementation; invention decisions recorded in plan decision tables; `doc/implementation/plan.md:30-35` ground rules 6 (interface docs updated in the task that changes protocol behaviour) and 7 (stop-and-report if an architecture-doc decision must change)
- [scout S2] UNVERIFIED: test comment :4683-4684 cites "plan 3.4's 65_536-LINE pending BUDGET, which `interpret` pins in ITS OWN unit tests" — no such budget exists in current core/src/protocol/interpret.rs (would be verified by git history of interpret.rs)
- [scout S1] UNVERIFIED: high-side test comment :4757 says "4096 OVER the limit" but the streamed value is 73_728 = 65_536 + 8_192 (comment/value mismatch; would be verified by the test's own git history)
- [scout S2] Stale cite: `.agents/plans/2026-12-04_phase-7-plugins-integration/briefs/T6.md:69` and 01_plan.md cite the constant at `transport.rs:212` — current location :257 (historical record, not to be edited per non-goals)
- [scout S2] In-repo origin record is issue #24 (.agents/plans/2026-12-22_progress-long-running-2/04_impl.md:62,91); the issue body states #24 is superseded by #27 — not a blocker, noted for the plan's commit/issue references

## Open assumptions (settled — research + gate)

- The full removal set for "every `PENDING_MAX_BYTES` reference" at BOTH sites: whether `AnswerLine::TooLong`, `Attempt::PendingFull`, the `TooLong → PendingFull` wiring (:1488-1490) and the `SessionFailure::NotAtEndpoint` mapping (:1055-1063) become dead code once the cap is gone (`PendingFull` is produced only from `TooLong` per the scan; whether `NotAtEndpoint` has other producers is UNVERIFIED) — research must settle what stays, what goes.
  - **Resolved (research S1/S2 — cited facts):** `AnswerLine::TooLong`, `Attempt::PendingFull`, the `TooLong → PendingFull` wiring (:1488-1490) and the `refuse` arm (:1055-1063) all become fully dead and are removed; `SessionFailure::NotAtEndpoint` keeps 6 non-cap producers and STAYS (all 7 `SessionFailure` variants stay; `failure_text` @ cli/src/session.rs:380 needs no edit).
- Whether `StreamerSpec`/`streamer_work`/`start_streaming_peer` (:4589-4678) are used by tests beyond the two cap tests — determines whether the helpers are deleted with them (the scan implies the cap tests are their only users; UNVERIFIED workspace-wide).
  - **Resolved (research S2 — cited facts):** confirmed — the two cap tests are the ONLY users, workspace-wide; `StreamerSpec`/`StreamingPeerJob`/`streamer_work`/`start_streaming_peer` are deleted with them. `reader_over` and the `SplitLinePeerJob` family SURVIVE (the T15 tests use them).
- The replacement wording for core-protocol.md:481-485: the user approved rewriting the paragraph, not the wording; the current text is phrased as a bound on the *input of one connection* (daemon-side) while the cap bit both sides — the plan must draft wording that states the unbounded behaviour accurately.
  - **Resolved (plan T1 step 8):** the plan drafts the replacement wording; required claims pinned (no maximum size; the buffer grows to the peer's largest legitimate frame; the old bound was a transport resource limit, not a protocol rule; issue #27 reference).
- Whether the one-byte-at-a-time read design (module doc :160-163) must stay: the issue does not ask to change reads; T15's rationale for keeping it cited the two pinned tests, which are now deleted per Q2 — the plan decides scope (the spec proposes nothing).
  - **Resolved (gate D1=A):** the reads STAY one byte at a time; module-doc sentence (b) (transport.rs:161-164) is rewritten to drop the dead "two pinned tests" clause and keep the decision-39 deadline rationale. No read-code change.
- The issue's 93,827-byte frame measurement should be re-verified against the current build when running the repro (measured on "same build" per the issue; UNVERIFIED at HEAD `7841552`).
  - **Still UNVERIFIED (kept marked):** scouts are read-only; the implement phase's repro run verifies it. The acceptance gate is exit 0 + the full listing, not the exact byte count.
- The stale test comment at :4683-4684 (citing a non-existent `interpret` budget) disappears with the deleted test; confirm no other code cites that comment or the "plan 3.4 budget" idea.
  - **Resolved (research S4 — cited facts):** nothing else in the workspace cites the comment or the budget idea; `core/src/protocol/interpret.rs` never contained such a budget (its git history has no `budget`/`65_536`/`65536` ever); the comment disappears with the deleted test.

## Clarifications

- Q1 — Scope: remove the cap at both reader sites (`StreamText::read_text` :541 and handshake `read_answer_line` :1659, constant gone entirely) or only at the issue's named site? -> "both"
- Q2 — The two cap-pinning tests (:4681, :4756): rewrite to pin the unbounded behaviour, or delete? -> "delete"
- Q3 — May the fix rewrite core-protocol.md:481-485 (the only doc passage fixing the 65 536 bound) to state the pending buffer is unbounded / frames have no maximum size? -> "rewrite that paragraph"
- Q4 — Acceptance as recorded (issue repro + GUI observable + fmt/test gates): anything to add or change? -> "no"
- Q5 — Non-goals (chunking, raising the cap, GUI lost: visibility, historical plan-doc edits, decode granularity, Lost/Ended convention): correct? -> "confirmed"

## Gate amendments

Gate answers applied at freeze (02_decisions.md, resolved):

- D1 (answered A): resolves open assumption 4 — the one-byte-at-a-time read design REMAINS; module-doc sentence (b) (transport.rs:161-164) is rewritten to drop the dead "two pinned tests" clause and keep the decision-39 deadline rationale. No spec-text change.
- D2 (answered A): no checkpoints — no prototype, no review barrier; implementation is fully unattended; acceptance is the issue repro + the GUI observable. No spec impact.
- D3 (answered "A, but note down to create a follow-up task to improve performance later"): the O(n²) terminator scan (transport.rs:552) is ACCEPTED for now; a follow-up task to optimize it is RECORDED (03_plan.md "Follow-ups"; T1 commit body) and is to be created later as its own task/plan. No spec-text change — the optimization stays outside this fix.
- D4 (answered A): T1 remains ONE task despite the oversized brief (ratified). No spec impact.

## Handoff

Status: ready
Next: ./01_research.md
Open questions for planning: the dead-code removal set for the handshake cap machinery (`AnswerLine::TooLong` / `Attempt::PendingFull` / `SessionFailure::NotAtEndpoint` producers); whether the streaming-peer test helpers have users beyond the two deleted tests; the replacement wording for core-protocol.md:481-485; whether the one-byte-at-a-time read design stays; re-verification of the issue's frame-size measurement at HEAD.
