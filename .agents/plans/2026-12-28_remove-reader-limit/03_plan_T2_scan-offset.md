---
type: plan-task
title: Scan the pending terminator once per byte
id: T2
---
Plan: [03_plan.md](./03_plan.md)
# T2 - Scan the pending terminator once per byte

**Depends on:** T1 (DONE, commit 5072cd3)
**Provisional until:** -
**Size:** 1 file (core/src/technical/transport.rs); ~10-40 production LOC + exactly one named test.
**Why:** Issue #27 follow-up FU-1 (03_plan.md Follow-ups), pulled into this plan by the user after acceptance (decision I2): the GUI assign-categories window "takes very long" on a ~400-entry store. Scout diagnosis (run 01MAYK7M72AFH25M6R4Q5WK7CN/scout-slow2): the O(n²) terminator scan dominates — for the 93,794-byte 400-row frame it costs 11.80 s (debug) / 2.16 s (release) of the 14.43 s / 2.82 s wall; scaling is quadratic (100→200→400 rows: 1,169→3,815→14,426 ms debug; an a·n²+c fit predicts 14.40 s, measured 14.43 s); the 1-byte loopback reads + per-read deadline re-arm cost only 0.065 s. The GUI re-pays the full scan per assignment (each assign_choose sends SetCategory + a fresh ListUnclassified, gui/src/model.rs:763-770) — a GUI-side multiplier, out of scope here, noted for the GUI /spec discussion.
**Current state (verified at 5072cd3; scout cites):**
- `terminator_index(&[u8]) -> Option<usize>` @ transport.rs:270 — scans the whole slice.
- Call site 1 — `StreamText::read_text` @ :541: after appending the 1-byte read (`pending.extend_from_slice` @ :540) it rescans ALL pending bytes → for an n-byte single-line frame, scans 1+2+…+n = n²/2 ≈ 4.4e9 comparisons at n=93,827.
- Call site 2 — handshake `read_answer_line` @ :1630: same full rescan, but the answer line is tens of bytes → negligible; it shares the helper.
- `pending` field @ :387 (`Vec<u8>`); EOF half-line flush @ :507-537 depends on pending NON-EMPTINESS (unchanged by this task); remainder retention @ :591-592; 1-byte read loop @ :489-490 (fresh `vec![0u8]` per iteration); deadline re-arm per read @ :479-488 (decision 39 — STAYS, D1=A).
- Module-doc quadratic note @ :146-148 (added by T1 per D3=A step 9) — must be updated with the fix.
- Test seam: `reader_over(peer_end)` @ :4640 builds a `StreamText` over a real socketpair; tests call `read_text` directly (convention @ :230-236; example: `a_multibyte_character_split_across_the_reads_arrives_as_one_decoded_line` @ :4655).
**Already done / do not redo:** the cap removal (T1, 5072cd3); the module-doc unbounded rewrite (T1); the core-protocol.md rewrite (T1).
**Files:**
- Modify: core/src/technical/transport.rs (terminator_index :270, read_text scan call :541 + the pending/offset state :387 region, read_answer_line call :1630, module doc :146-148, one new test near the reader_over tests :4640+)
- Read first: core/src/technical/transport.rs (read_text :454-613 region, terminator_index :270-280, read_answer_line :1604-1650, reader_over + tests :4640+)
**Interfaces:**
- Consumes: nothing new.
- Produces: nothing new public. Internal: the scan becomes incremental (each pending byte examined for the terminator at most once per frame). `terminator_index`'s signature may gain a start-offset param or be replaced by an incremental scan — internal choice. Wire behaviour unchanged; no protocol change.
**Implementation brief:**
1. Make the terminator scan in `read_text` incremental: track how many leading pending bytes are already known terminator-free (a scan-offset field on `StreamText`, or an equivalent local), so each read rescans only the newly appended bytes → O(n) total per frame. A `\n` is one byte and cannot span reads, so scanning from the offset is safe.
2. Keep the offset consistent wherever `pending` changes: growth (:540), line consumption/retention (:560-603 region incl. the remainder retention :591-592), EOF half-line flush (:507-537). Any place pending is truncated/retained/reset must keep the offset meaning correct (reset to 0 where appropriate). The EOF flush's emptiness-based condition is UNCHANGED.
3. Adapt `read_answer_line` (:1630) mechanically to whatever `terminator_index` becomes (it shares the helper); a full scan there is acceptable (tens-of-bytes lines) — do NOT add offset state for it unless the helper change forces it.
4. Do NOT change the read code: the 1-byte reads (:489-490) and the per-read deadline re-arm (:479-488) STAY (D1=A — widening was rejected at the gate, and the scout evidence shows syscalls cost 0.065 s of 2.8 s; widening would reopen the decision-39/T15 design for no gain). Do NOT hoist the per-iteration `vec![0u8]` (out of scope).
5. Update the module-doc quadratic note (:146-148): the terminator scan is now linear in the pending length (each byte scanned once); keep the surrounding unbounded-buffer text accurate.
6. ADD EXACTLY ONE named test (FU-1: "plus one named test"; convention: long lowercase sentence-name, a_/an_/the_): via the `reader_over` seam, feed ONE long single-line frame (≫64 KiB, e.g. ~200 KiB of arbitrary non-terminator content, then `\n`) and assert it arrives intact as one decoded line. No other test additions; no timing assertions (flaky).
7. Gates: `cargo fmt --all` (then `--check` clean); `cargo test --workspace` SERIALLY (never two cargo-test invocations at once — AGENTS.md); then the repro measurement (see Tests/acceptance).
8. Commit (the ORCHESTRATOR does it, not you): heading `perf(core): T2: scan the pending terminator once per byte` (≤72 chars); body notes FU-1 / issue #27 follow-up, the user's revocation (decision I2), and the measured improvement.
**Pinned decisions:** D1=A (one-byte reads STAY — step 4); D3=A originally deferred the optimization — the user revoked the deferral (decision I2) and it lands here as T2; FU-1's shape (scan offset + one named test) IS the scope (decision I3: no read widening).
**Edge cases / failure modes:**
- The offset must NEVER skip a potential terminator: bytes [0..offset) are known terminator-free ONLY because they were scanned; if the scan finds `\n` at p, the frame ends at p and the offset state resets with it.
- Retention paths (:591-592 remainder, :560-603) and the EOF flush must not leave a stale offset (e.g., pending truncated → the offset must shift or reset).
- `read_answer_line` shares `terminator_index`: a signature change touches :1630 — adapt minimally; its behaviour must not change (short lines).
- The deadline re-arm per read (:479-488) and the 1-byte read (:489-490) are UNCHANGED — a diff touching them is scope creep.
- The T15 tests (multi-byte split, German umlauts) and transport_lifecycle/import_lifecycle must still pass — they pin decode granularity and the handshake refusals.
**Tests / acceptance criteria:**
- `cargo fmt --all -- --check` → clean.
- `cargo test --workspace` (serial) → all pass incl. the ONE new test; the T15 tests, transport_lifecycle, import_lifecycle still pass.
- Repro measurement (scout's method: fresh store, ONE consistent data-dir, port 47998, kill the spawned daemon between runs — it outlives the CLI exit by --idle-timeout=900 and keeps the port bound): 400-row store, `phin-cli --data-dir=<store> list-unclassified` → exit 0, full 400-row listing, wall time at the non-scan floor. Scout baseline at 5072cd3: debug 14.43 s (scan 11.80 s) / release 2.82 s (scan 2.16 s); after the fix expect ~2.7 s debug / ~0.7 s release (machine-dependent — the gate is the quadratic term gone, not an exact number).
**Success check:** `cargo fmt --all -- --check` clean AND `cargo test --workspace` passing (serial, incl. the new test) AND the 400-row repro exiting 0 with the full listing at the non-scan floor wall time.
**Review focus:** (1) offset correctness — no skipped terminators across growth/retention/EOF paths; (2) read code + deadline re-arm UNCHANGED (D1=A); (3) read_answer_line adapted without behaviour change; (4) exactly one new test, sentence-name convention, no timing assertions; (5) module-doc note updated accurately; (6) no scope creep (no widening, no buffer hoisting, no GUI/cli/proto changes, no per-assignment refetch redesign).
**Out of scope:** widening the 1-byte reads (D1=A; evidence: 0.065 s of 2.8 s); the GUI's per-assignment full refetch (gui/src/model.rs:763-770, :776-795 — GUI territory, candidate for the GUI /spec); hoisting the per-read `vec![0u8]`; any cli/gui/tui/proto change; new machinery beyond the offset + one test.
**References:** 01_research.md / 00_spec.md (frozen); scout run 01MAYK7M72AFH25M6R4Q5WK7CN/scout-slow2 (measurements + cites); 03_plan.md Follow-ups FU-1; 04_impl.md decisions I2/I3 + amendment C2.