---
type: plan-implementation-state
title: Classifier scoring cache + batched encoding (issue #20) — implementation state
---
# Implementation state
Plan: ./02_plan.md (overview; task briefs are 02_T<n>_<slug>.md; no prototype briefs)
Plan format: detailed-v2
VCS: git | branch: main | base: ab044102436d0dbd1ac38a8aa913db990113d6db | plan commit: ad7fd017cd3fde4f1109368533e49ea9eb9a7ebf

## Item state
| id | status (TODO | DOING | REVIEW | USER_REVIEW | DONE | BLOCKED(user-decision)) | cycles | commit (sha) | dsa (optional) |
|----|-------------------------------|--------|--------------|----------------|
| T1 | DONE | 1 | 9a27d8a875f10169b5bcce72a05a24aa7b05e5d2 | dev:01MAECMJFY23FDEBVD348ABDW8/tasks:0; rev:01MAEEPX3J5RQTX8CM06FX88JC |
| T2 | DONE | 1 | c39277bb495c565964ea71663202b94f2eee26e8 | dev:01MAEFP0ZMPQQDAE1ZMDZMQW5J/tasks:0; rev:01MAEH4NJ7PX2QDAY25AZRET5X |
| T3 | DONE | 1 | 6951987d1cdebf70afeac338f286719529f0f87d | dev:01MAEJ3X52YGF8A9BFXHBXA2AR/tasks:0; rev:01MAEPEQP405CWCS5T1YX3Q8Q0 |
| T4 | DONE | 1 | ad602069e54a799d021826abb54327d68369a6da | dev:01MAEQVX2XW9DHF264H5F40ZM7/tasks:0; rev:01MAEVT6BZBR5V2HDVRQRJ588K |
| T5 | DONE | 1 | 6c3da9a95b81b86bfaed6d4d503dc5549f9459b2 | dev:01MAF0ZYK5V5JPFHM7VHZ6G0RV/tasks:0; rev:01MAFC5WXKPH3D788TMXRSQGQS |

## Findings log (implementation)
- [developer] tokenizers 1.0.0 `EncodeHandle` iterator yields `(usize, Result<Encoding>)` in COMPLETION order (`tk-encode::HandleIter`) — batch results must be placed by index — source: T1 dev handoff (tk-encode)
- [developer] T1 ignored real-model equivalence test: cosines 0.999999988–1.000000022 over 10 texts (worst ≥ 0.9999 per decision 16); throughput single 517.67 ms/text vs batched 317.53 ms/text (~1.6× at B=10) — source: durable run 01MAEE5MT79HB4CW960RKNEMTV output
- [developer] candle-core 0.11.1 `Tensor::dims()` returns `&[usize]` (not Result) — source: T1 dev handoff
- [reviewer] T1 APPROVE cycle 1; LOW findings: mask-fallback sync logic duplicated between `encode_batch` and `pad_rows` (verified identical composition; candidate cleanup for a later pass); `pad_rows` signature deviates from the brief sketch (documented, sound); B=1 batch case structurally untestable model-free; handoff baseline test-count was misremembered (513/3 is current) — source: T1 review 01MAEEPX3J5RQTX8CM06FX88JC
- [reviewer] parallel `cargo test` invocations race on daemon/scratch (`plugin_contract` flake) — run the gate serially — source: T1 review notes
- [reviewer] T2 APPROVE cycle 1; LOW findings: StubEncoder::encode_batch override shadows the trait default body (no test exercises EncoderLike::encode_batch's default anymore — fix while T3 touches same code); `chunk.iter().zip(vectors)` leaves trailing None on a short encoder answer (safe direction, optional assert); with the REAL encoder one bad text zeroes all 64 scores of its chunk (brief-pinned) — T3's cache must not make that permanent; `Some(_scorer)` placeholder binding in view.rs:212 — source: T2 review 01MAEH4NJ7PX2QDAY25AZRET5X
- [developer] T3 ignored real-model route: first pass 20 texts / 14-node tree encoded 5.73 s; second load re-reads sidecar, 20 cached dots in 1.87 ms, ZERO encoding, answers identical — source: `cargo test -p core --lib -- --ignored --nocapture the_persisted_sidecar` (durable T3 dev run)
- [reviewer] T3 APPROVE cycle 1 (real-model route re-run independently: 5.73 s encode / 2.1 ms cached, answers bit-identical); LOW findings: parse-comment wording overstates stamp guard (rows before a later matching stamp kept — harmless, render always stamps first); brief test (b) pinned at classifier level not through view threshold gate (documented) — source: T3 review 01MAEPEQP405CWCS5T1YX3Q8Q0
- [reviewer] if persist fails, dirty stays set and the next command retries the write — source: T3 review notes
- [reviewer] T4 APPROVE cycle 1; MEDIUM (non-blocking): unit test `once_a_command_completes_the_full_window_is_available_again_on_the_shared_clock` STEP-4 remainder assertion is vacuous (elapsed ≈0 ⇒ 60 in any mutant) — behaviour itself pinned non-vacuously by the new lifecycle test; strengthen by ageing the clock before the terminal frame; LOW: core-protocol.md:31-32 wording muddy; LOW: LatchSink decodes every delivered line twice (cost only) — source: T4 review 01MAEVT6BZBR5V2HDVRQRJ588K
- [reviewer] analysis plugins stay capped by `DEFAULT_ANALYSIS_TIMEOUT_SECS=60` (analysis_host.rs:81-130) — a 30-min PLUGIN-based analyze would die there, not in the idle window (out of T4 scope, worth knowing for issue #20) — source: T4 review notes
- [reviewer] `CommandClock` is `Rc<RefCell<..>>` — safe only while a connection pair never crosses threads; a future worker-thread session needs Arc+mutex — source: T4 review notes
- [reviewer] T5 APPROVE cycle 1 (diff = exactly the accepted one-line AGENTS.md bullet). Pre-existing flake recorded for a possible future task: cli session suite `cleanup()` (cli/src/session.rs:889-905) unconditionally `remove_dir`s the shared `test-scratch-cli-session/p<pid>` segment — within-process race between sibling threads can ENOENT a sibling test (observed once: `t13_an_unseedable_store_warns_and_the_open_continues`; second run green) — source: T5 review 01MAFC5WXKPH3D788TMXRSQGQS

## Decision log (implementation)
| # | decision | rationale | decider (agent|user) | status (JUSTIFIED | NEEDS_USER resolved) |
|---|----------|-----------|----------------------|------------------------------------------|
| I1 | Keep T2/T3-review MEDIUM-adjacent and LOW findings (mask-sync duplication, vacuous T4 unit-test assertion, doc prose wording, double decode) as later-pass candidates, not in-task fixes. | All four reviews APPROVED with findings at LOW/MEDIUM test-strength/cost only; behaviour pinned elsewhere (lifecycle test, poison tests); no correctness impact; per skill, commit on APPROVE. | agent | JUSTIFIED |
| I2 | Persistence-reflection offer made at all-DONE final report; user answered YES; reflection performed. | Skill mandates the offer at every all-DONE final report. | user | NEEDS_USER resolved |
| I4 | Persistence-reflection offer repeated at the re-completion all-DONE report (after T5); user answered **"No reflection. Task is finished."** — no further reflection. | Skill: offer at EVERY all-DONE final report; user declined the second offer explicitly. | user | NEEDS_USER resolved |
| I5 | User directive: create a merge request that auto-closes issue #20; user pushes manually. Branch `classifier_cache` cut at HEAD (user-authorized deviation from current-branch-only rule); PR body carries "Closes #20". | GitHub closes #20 on merge only via the PR body keyword; remote main is at ab04410 so the PR diff is the whole run. | user | NEEDS_USER resolved |
| I3 | Reflection result: ONE strong-evidence candidate (serial-gate rule: parallel `cargo test` runs race on daemon/scratch fixtures — `plugin_contract` flake; recurrence proved across T1-T4 reviews, T1 review diagnosed own parallel runs). Proposed as AGENTS.md addition; awaiting explicit accept/decline for follow-up task. Other observations (tokenizer completion-order, Rc clock caveat, plugin 60 s cap) are one-off/mechanical - not suggested. | Skill: only strong-evidence candidates; project-skill/AGENTS.md target needs explicit user acceptance before task creation. | agent | NEEDS_USER resolved |

## Plan amendments
### C1 - T5 (add)
- Added follow-up task T5 (new `02_T5_agents-md-serial-gate.md` + Task-index row): persist the serial-gate rule to `AGENTS.md`.
- Reason: persistence reflection at the all-DONE report; user answered "yes" to the offer and explicitly accepted this specific candidate (decision I3 -> acceptance).
- Source: user verdict 2026-12-22 reflection exchange; evidence trail in the findings log (T1 review false-failure diagnosis; rule held across T2-T4).

## User review log (implementation)
<!-- no checkpoints in this plan (decision 12: user declined all barriers). -->
