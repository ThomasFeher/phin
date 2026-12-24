---
type: plan-implementation-state
title: Progress for long-running commands (issue #21) — implementation state
---
# Implementation state
Plan: ./03_plan.md (overview; task briefs are 03_plan_T<n>_<slug>.md; no prototype briefs in this plan)
Plan format: detailed-v3
VCS: git | branch: main | base: 0260bf64fcfb68200aae681874dd4a81ccf7ea69 | plan commit: 349f8eb

## Item state
| id | status (TODO | DOING | REVIEW | USER_REVIEW | DONE | BLOCKED(user-decision)) | cycles | commit (sha) | dsa (optional) |
|----|-------------------------------|--------|--------------|----------------|
| T1 | DONE | 1 | 1fd8833 | dev:01MAHE528VM76VJBKVA7BADVKB/dev-t1; rev:01MAHH2Y1W1A302800FCQQF29N/rev-t1 |
| T2 | DONE | 1 | ec3422a | dev:01MAHJAGAXRNHNGW47Q6TJSZR5/dev-t2; rev:01MAHN006D237FGD43VJZC8B4K/rev-t2 |
| T3 | DONE | 1 | 9a3b62d | dev:01MAHQ7901Y2YV1AMFRHB88HQH/dev-t3; rev:01MAHTTY2CABKHRG3ENW8GQ4CH/rev-t3 |
| T4 | DONE | 1 | 78d4ef2 | dev:01MAHWAVR63NZPXEECAXRD8GV3/dev-t4; rev:01MAJ8EF0TCTF9DSFY5W54EMP3/rev-t4 |
| T5 | DONE | 1 | 8c8e65a | dev:01MAJGBZ1QGQR868T6DF549PE3/dev-t5 (session corrupted, handoff unusable); rev:01MAKVCYTFSX9PAAHH3QVH0JPR/rev-t5 |
| T6 | REVIEW | 1 | | dev:01MAKX2DTKGXY1FWY0BMAGVV08/dev-t6; rev:01MAM0P3P6Q4KW14FAQZ6NM8P1/rev-t6 |
| T7 | TODO | 0 | | |

<!-- Checkpoint B1 (kind: review, ref T4, position after T4) is a user barrier on the T4 row; no separate row. -->

## Findings log (implementation)
- T5 developer run (dev-t5) model-collapsed across two generations: final messages garbled multilingual output, no usable handoff (follow-up gen2 still corrupted). Tree diff coherent (gui/main.rs +346, gui/model.rs +77, model_headless.rs +109, view.rs untouched), cargo check -p gui --all-targets clean. Session declared irrecoverable; reviewer dispatched to judge diff against brief directly.
- [reviewer] T4 APPROVE cycle 1: key handler never blocks, non-blocking try_recv drain, new pins prove progress + `working…` drawn BEFORE result frame; lost-mid-session ordering + render-shape pins preserved; persistent-worker deviation provably forced by Client's Rc clock (transport.rs:337) and preserves all D4-A invariants — source: rev-t4
- [reviewer] minor notes (accepted unfixed): vestigial inner loop main.rs:209; Esc-leave-while-busy leaves queued fetches running (prompt busy-blocked until drained); `working…` row clipped when scrolled back (scrollback>0) — cosmetic — source: rev-t4 findings 2-4
- [reviewer] note: 2ms pump sleep lives in model.rs (sleep, not thread/channel; purity gate app.rs-only unaffected) — source: rev-t4 finding 5
- [reviewer] T5 APPROVE cycle 1: worker never touches UiModel (channel-only captures), no busy-never-clears path (Client::run returns on every path; worker panic/disconnect -> synthesized Lost; outcomes_pending consistent), startup order unchanged (app.client=None pre-worker is necessary — daemon serves one connection to completion), pinned status strings byte-identical to old mapping, headless gates green, Unicode sweep clean — dev-session corruption left no trace in code; 4 informational notes (draw->drain->dispatch frame order safer than brief; take()-restore channel window; startup-progress status rewrite harmless; multi-command batch partial-send drops rest behind one Lost) — source: rev-t5
- [developer] T4: `cli::session::Client` is NOT `Send` — holds `SharedClock = Rc<RefCell<CommandClock>>` from transport; per-command moved client cannot compile on a worker thread. Implemented ONE persistent worker thread that CREATES/owns the Client on itself (never crosses boundary; no Rc leaks by construction), commands via mpsc, connection reused (one hello, many commands). D4-A (worker thread + mpsc in main.rs) shape unchanged. — source: dev-t4
- [developer] T4: worker copies non-Clone `&Event` frames into owned proto frames (`owned_event`/`owned_reason`) before channel send; `Client::run` untouched; worker panic -> synthesized `Outcome::Lost`; REPL fallback routed through same seam. — source: dev-t4
- [reviewer] T3 APPROVE cycle 1: D6-B arm exactly as specified (last_command only, gated on in_flight, inert after terminal; no commands_read mutation; sole commands_read mutator is read side :581); doc edit confined to Shutdown row, proto doc-pin proves; developer's inertness finding verified true (single in_flight=true writer :676; analysis host table/end/error only); A3 evidence checked against code — source: rev-t3
- [reviewer] minor (T3, unfixed by design): transport.rs:232,:414,:2391 + transport_cfg.rs:403 doc comments still quote "without commands" (brief said keep everything else); optional wording drift — source: rev-t3 finding 2
- [developer] T3: D6-B arm (outbound progress/log while in_flight re-arms clock) is inert in every current connection shape — daemon clock's in_flight never set; interface sink never writes progress/log; direct clock test only (mutation-verified). Real content of T3 = protocol/doc rule. — source: dev-t3
- [developer] T3: analysis_host.rs read loop accepts ONLY table/end/error (probe refused, any other event => invalid_line) — a fake plugin cannot stream progress to the wire; brief step 5 impossible. — source: dev-t3
- [developer] T2: brief internal contradiction (step 3 "every ~2 MB when total unknown" vs step 4/edge-cases/acceptance "content_length None ⇒ milestone-only, no byte counters") — developer implemented the latter (majority + pinned acceptance); 2 MB fallback left dead deliberately — source: dev-t2 handoff
- [developer] T2 extensions beyond pinned interfaces: `PhaseStream::progress_with_unit` (T1 `progress` delegates, pins untouched); `ureq_fetch` now `pub(crate)` and production `classifier_for` routes through `ensure_model_with(…, &ureq_fetch)` because the text-only `ensure_model` adapter would drop byte events; `ensure_model` public signature preserved — source: dev-t2 handoff
- [reviewer] T1 APPROVE cycle 1: PhaseStream invariants + tree→scoring→tables→result ordering + OnceLock-once tree phase all implemented and test-pinned; diff confined to the 4 briefed core files; verified old pins pass unchanged (no [classifier] in those fixtures); seam and progress-before-error judged acceptable — source: rev-t1
- [reviewer] note for T4/T5: UI must tolerate progress frames before an `error` terminal (classifier-configured + unknown analysis name now emits tree/scoring progress before error) — source: rev-t1 finding 2
- [reviewer] note for T4/T5: scoring report can legitimately end done < total (blank texts unresolved; short encoder vectors); UI must not wait for done==total to close a phase — source: rev-t1 finding 3
- [reviewer] note: report TABLES phase is cancel-blind inside the table loop (pre-loop cancel check intact); pre-existing out-of-scope cancel-plumbing matter — source: rev-t1 finding 4
- [reviewer] T2 APPROVE cycle 1: wire additive, sha256/atomic/timeout guarantees untouched, ~100 events per 470MB file with final done==total exactly once, joined warn gone (warn only genuine problems), doc pins green; extensions (progress_with_unit, ureq_fetch pub(crate) via ensure_model_with) ruled necessary not scope creep — source: rev-t2
- [reviewer] minor (finding 1, unreachable via ureq): over-delivering fetcher (more bytes than promised content_length) spams per-read events after first over-crossing; suggested clamp next_at = done + step — source: rev-t2 (not fixed, unreachable today)
- [reviewer] notes for later tasks: file_phases keyed by name ⇒ a retry path would need a fresh phase per attempt; byte-progress-before-warn coverage gap in analysis_work (successful cold download test) — source: rev-t2 findings 2,3,5
- [developer] brief's assumed pin churn for analysis_work pins (:2058-2076, :2154, :2795-2801, :2911-2918, :3437-3446/:3532-3557) does not occur: those fixture stores have no [classifier] configured, so tree/scoring phases legitimately don't exist and the pins pass unchanged (progress_of == [(1,1,"")] is now the byte-identical TABLES-phase frame) — source: T1 dev handoff, cargo test -p core green
- [developer] added test-only seam `AnalysisWork::classifier_encoder_test` (+ `PhaseStubEncoder`), pattern copied from existing `classifier_fetch_test`; needed for stub-model acceptance tests without a real model — source: T1 dev handoff (addition beyond pinned Interfaces list)
- [developer] interpretation: PhaseStream with total==0 answers Ok(()) silently (no later TotalPassed(0)); no T1 caller passes (done>0, total=0) — source: T1 dev handoff
- [developer] new (allowed) wire shape: classifier-configured + unknown analysis name now streams progress lines before the interpreter's error event (progress-before-terminal is doc-allowed) — source: T1 dev handoff

## Decision log (implementation)
| # | decision | rationale | decider (agent|user) | status (JUSTIFIED | NEEDS_USER resolved) |
|---|----------|-----------|-----------------------|------------------------------------------|
| 1 | Gate check passed: detailed-v3 plan accepted (frozen 00_spec.md, resolved 02_decisions.md, task index 1:1 with T1–T7 files, checkpoint B1 review after T4 references existing T4) | format gate per implement skill | orchestrator | JUSTIFIED |
| 2 | Untracked legacy directory `.agents/plans/2026-12-22_progress-long-running/` (00_task.md + 01_research.md only, abandoned pre-v3 attempt at same issue) is dirty OUTSIDE the plan dir | VCS pre-flight rule 4: must not sweep foreign changes into task commits; staging is path-scoped so risk is nil, but user must decide commit/stash/leave | user | NEEDS_USER resolved: user said "Leave as-is, it is obsolete and can be ignored" — directory left untouched, never staged |
| 3 | T1 dispatched to durable developer run (cycle 1) | task index order, T1 has no dependencies | orchestrator | JUSTIFIED |
| 4 | T4 persistent-worker deviation (Client not Send) accepted; brief wording "one worker per command" superseded by committed code | reviewer proved forced deviation, all D4-A invariants held; user approved at B1 | reviewer + user (B1 approved) | JUSTIFIED |
| 5 | B1 verdict: approved — T4 committed 78d4ef2, T5 unblocked (D7-A barrier consumed) | user manual inspection | user | JUSTIFIED |
| 6 | T3 reviewer's minor doc-comment drift (transport.rs:232/:414/:2391, transport_cfg.rs:403 still quote "without commands") left unfixed | brief said "keep everything else"; optional note, row itself authoritative | orchestrator | JUSTIFIED |

## Plan amendments
### A1 - T2 (format ambiguity in brief)
The T2 brief's Files-section line for cli/src/render.rs is garbled about the byte-render format; the pinned example in brief step 6 is authoritative: `progress analyze 211/470 MiB model.safetensors` ("MiB" once after the counters). Dispatched T2 with that clarification; no plan-doc rewrite needed (step 6 already carries the literal). Decider: orchestrator, source: T2 brief internal text. Logged for the record.
### A2 - after T2 review: brief contradiction resolved (plan gap, no doc rewrite)
T2 reviewer confirmed (finding 4): the 03_plan_T2 brief contradicts itself (step 3 "every ~2 MB when total unknown" vs steps 4/edge-cases/acceptance "content_length None ⇒ milestone-only"). Implementation follows the PINED shape consistently; reviewer ruled it a plan gap, not a code defect. Resolution recorded here per reviewer's required action; task file left as-is (its pinned acceptance already states the implemented behavior). Decider: reviewer + orchestrator, source: rev-t2.
### A3 - T3 (lifecycle-test step withdrawn, arm-inert fact recorded)
Decider: developer (code-verified) + orchestrator (accepted). Source: dev-t3 handoff with mutation check. Evidence: (1) the D6-B re-arm arm is observationally inert in the current build — the daemon-side clock's `in_flight` is never set (daemon never writes inbound commands) and the interface-side sink never writes progress/log; session survival during streaming comes from #20's untimed in-flight reads + terminal re-arms; the direct clock-level pin is the only test that can exercise the arm (mutation-verified: removing it fails only that test). (2) Brief step 5 (child-daemon lifecycle test with sleep-with-progress fake) is impossible: `analysis_host.rs` accepts only `table`/`end`/`error`; a plugin progress line becomes an invalid-line. Amended 03_plan_T3_liveness-rearm.md: step 5 + lifecycle acceptance withdrawn with evidence inline. Content of D6-B remains the protocol/doc amendment itself, which is what the user decision D6-B asked for. Optional future pin (sleep-with-slow-files on fake_importer.py) noted in the amendment, not tasked.

## User review log (implementation)
### B1 (barrier on T4) - pending
- Change: uncommitted T4 work — `tui/src/main.rs` (persistent worker thread + mpsc Daemon, poll-driven app_loop), `tui/src/model.rs` (CommandRunner split start/poll + Activity + shared fold), `tui/src/app.rs` (non-blocking handle_key, busy/`working…` + spinner, submits-while-busy ignored, AssignScreen.busy repurposed), tests `tui/tests/tui_lifecycle.rs` (+2 new pins), `tui/tests/main_open_assign.rs`, `tui/tests/assign_screen_state_machine.rs`
- Run: `cd /mnt/ssd/tom/src/phin && cargo build -p phin-tui -p phin-core -p phin-cli && rm -f /mnt/ssd/tom/src/phin_test/2025/state/core.lock && ./target/debug/phin-tui --data-dir=/mnt/ssd/tom/src/phin_test/2025`
- Expect: inside the TUI type `analyze biggest-spendings` — status/log row shows `working…analyze` with rotating spinner immediately, live `progress …` lines stream per text DURING the run (never a silent hang), result tables after; keystrokes stay responsive (typing/scrolling works mid-command); submits while busy are ignored; `quit` exits cleanly (exit 0, daemon left running is fine). Optionally try `import` or arrow/scrollback mid-command.
- Provisional after this: T5 (GUI — provisional until B1 per D7-A) then T6, T7; verdict: approved -> commit T4+B1, start T5; changes -> dev cycle with your feedback; rejected -> discard|keep|re-plan question
- Verdict: approved — user approved after manual TUI inspection on warm store; committed as 78d4ef2, T4 DONE, T5 unblocked
