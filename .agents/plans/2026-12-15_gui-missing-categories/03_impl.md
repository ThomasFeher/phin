---
type: plan-implementation-state
title: Fix issue #16 — implementation state
---
# Implementation state
Plan: ./02_plan.md (overview; task briefs are 02_T<n>_<slug>.md)
Plan format: detailed-v2
VCS: git | branch: missing_categories (created externally from HEAD=5873b7b at 2026-12-16 22:17 by user-side tooling — not an agent action; T1/T2 commits predate the switch on main; matches repo convention analyze_dropdown/import_file_selector; origin/missing_categories exists) | base: f4e69020ceb35e04c62ef561c3d0f3717c6c5656 | plan commit: aa84d76

## Item state
| id | status (TODO | DOING | REVIEW | USER_REVIEW | DONE | BLOCKED(user-decision)) | cycles | commit (sha) | dsa (optional) |
|----|-------------------------------|--------|--------------|----------------|
| T1 | DONE                          | 1      | cdb947d      | dev:01MA07GKRP4J745988MXSYDJSD/tasks:0; rev:01MA08MXB0WJS5ED69B8RGGMTE/tasks:0 |
| T2 | DONE                          | 1      | 5873b7b      | dev:01MA0957F50NBRZZMHZNGMN2V5/tasks:0; rev:01MA0AF37PG8NR49NZSWWGB05W/tasks:0 |
| T3 | DONE                          | 1      | 1630b73      | dev:01MA0AWXJSV2PVV4S2A4PBCS8K/tasks:0; rev:01MA2VRHWPX08FJAZ72SWCENSR/tasks:0 |
| T4 | DONE                          | 1      | 9d3ed9e      | dev:01MA2WNKCH4MB68R237JPB9ZN0/tasks:0; rev:01MA2ZG1HVTXQHCWGGDEQ0957S/tasks:0 |
| T5 | DONE                          | 1      | 2bc82fe      | dev:01MA41Y1KD00N4R4ZC8NZW80PK/tasks:0@2; rev:01MA46T89TGZY5JZCTFZJKBWDQ/tasks:0 |
| T6 | DONE                          | 1      | a26628d      | dev:01MA47X94A3FKBA9HJVVBVMG97/tasks:0@2; rev:01MA4EXZQJCDH8KYJ426GWJFR2/tasks:0 |
| T7 | DONE                          | 1      | cb34b04      | dev:01MA4GH34QVHTHZWB18S1NKZYG/tasks:0; rev:01MA4K5A1D47RVCYCH5V5MT9RV/tasks:0 |
| T8 | DONE                          | 1      | 03d8495      | dev:01MA4NMF7DE958WQBY5HSR4AJP/tasks:0; rev:01MA4RMPSNCKKD3C3RT9BGEB8Z/tasks:0 |
| T9 | DONE                          | 1      | 07a9048      | dev:01MA4YRWMKX929VWH6WBP9ENXN/tasks:0; rev:01MA6WB0ZRCR1JDW0EMPB3K38T/tasks:0 |
| T10 | DONE                         | 1      | 7126835      | dev:01MA6XGNYT4191YT6PBH0XRYBV/tasks:0; rev:01MA731RBMBSZF4VP3EKEDAZB1/tasks:0 |
| T11 | Lazy model download (product-test follow-up) | TODO | 1 | — | — |
| T12 | Handshake store identity (product-test follow-up) | TODO | 1 | — | — |

## Findings log (implementation)
- [reviewer] T1 APPROVE; minor (non-blocking): R003 row architecture.md:14 still says "derived from rule files" — one-line follow-up may ride with a later task; reviewer suggested not blocking. Developer's two beyond-literal additions (plantuml CLS rectangle; models/ in deployment data-dir list) accepted.
- [reviewer] T2 APPROVE, no findings; TOCTOU note on exists()+write_atomic shape benign, brief-sanctioned.
- [reviewer] T3 APPROVE; minors fixed pre-commit: U+2019 apostrophe transport_cfg.rs:392, duplicate T3 state row. Verified: NotFound-only defaulting, single dotted/table path, (0.0,1.0] range, 4 named tests, renderer parity.
- [reviewer] T4 APPROVE; major (plan gap): ureq default TLS pulls first C build deps (aws-lc-sys/ring/cmake) — resolved by decision I2; pipe-path config rendering beyond brief accepted as harmless/protocol-safe; digests confirmed only by one-time ignored-test run per plan rule.
- [orchestrator] T5 dev run 01MA41Y1KD00N4R4ZC8NZW80PK gen-1 sealed with corrupted/garbled output (model decoding glitch), no usable handoff; tree was mid-work (Cargo.toml/lock + sentence_encoder.rs only). Same session re-opened via follow-up (gen 2, rid 01MA443G6CVB1ZX74RA4BBHVSN) to finish and hand off cleanly.
- [reviewer] T5 APPROVE; warn-once join (config complaints + load refusal, session-once) ACCEPTED by reviewer — documented here; info: OnceLock tree embeddings are session-stale if categories added mid-session (per brief spec, watch in T7-T10 UX); nit: 128-truncation can drop SEP — harmless, no action.
- [reviewer] T6 APPROVE; rulings (a)(b)(c) all ACCEPT recorded as C4; nit eprintln residue removed pre-commit; --year=YEAR flag convention accepted (brief shorthand superseded).
- [reviewer] T10 APPROVE; all 6 flagged deviations ACCEPTED (fetch/run in pure app.rs, Ctrl-C in Assign=>Prompt, busy dead field kept for interface pin, n-guard on empty list, REPL-fallback unknown-verb acceptable, indirect parse_verb-never-called assertion); Low finding (discarded fetch Outcome on Lost/Ended) no action required.
- [reviewer] T9 APPROVE; rulings handle_key(+model,+runner)/try_init/try_restore/non-empty Ctrl-C clear all ACCEPT; LOW over-scroll blank pane — fixed by orchestrator pre-commit (cap scrollback at rows-1 + page_up_never_blanks_the_log_pane test).
- [reviewer] T8 APPROVE; low finding: n-prefix leniency (no -> New("o")) — fixed by orchestrator pre-commit (space required; two new Invalid assertions). C5/C6 verified as amended.
- [orchestrator] T7 dev admitted process slip: ran git stash + git stash pop (forbidden for subagents); orchestrator verified net-zero (no stash entries, tree intact, HEAD unchanged). Instructed no repeats.
- [orchestrator] T6 dev run 01MA47X94A3FKBA9HJVVBVMG97 gen-1 sealed garbled ("calcul … Name too long"), tree clean (no changes). Same session re-opened gen-2 (rid 01MA491X19N9XB5Q8GRST2D4SZ) to redo T6 from scratch.
- [orchestrator] Branch switch noticed at T3 commit: missing_categories created externally (reflog 2026-12-16 22:17:59, "branch: Created from HEAD"), origin/missing_categories exists; no agent involved. Recorded in header; repo convention is per-run feature branches merged to main.
- [developer] (T1) 03_impl.md pre-existing modification noted, correctly identified as orchestrator state, not a developer change.
- [developer] (T11) Fetch-injection choice, per the brief's dev's-choice clause: `ureq_fetch` stays PRIVATE in `model_store` (API surface untouched — production keeps `ensure_model`), and the seam is a new `AnalysisWork::classifier_fetch_test: Option<Arc<dyn Fn(&str) -> Result<Box<dyn Read+Send>,String> + Send + Sync>>` field (the `program_overrides` seam's shape): `classifier_for`'s slot init still runs `model_store::ensure_model_with` on the seam, so the cache-verification + one-time semantics are the production ones under test. Warn-once text now joins the ONE fetch's progress lines with the config complaints and the refusal (still exactly ONE log event); an ensure refusal reuses today's load-refusal shape (`classifier model download failed: {store complaint} — classification stays rules-only`). Start-up hook `classifier_model_ready` → `classifier_model_notice` (config lookup + unknown-id warning only, stderr seam for its two new main.rs tests). The old warn-once test `classifier_model_load_failure_warns_once_per_session` became `classifier_model_download_failure_warns_once_per_session` (failing fake fetch ⇒ one WARN + rules-only); new pins: `the_model_fetch_is_the_first_classifier_uses_act_not_the_sessions_start` (construction never fetches; first analyze does; second analyze never refetches) + the two start-up tests in main.rs.

## Decision log (implementation)
| # | decision | rationale | decider (agent|user) | status (JUSTIFIED | NEEDS_USER resolved) |
|---|----------|-----------|----------------------|---------------------|
| I1 | T3 deviations accepted as-implemented: (a) four renderer arms for ThresholdOutOfRange, (b) Eq-dropped from DaemonFlagIssue/SessionFailure instead of bits-u64 payload, (c) threshold range (0.0,1.0] | brief's own edge cases + review focus + D18 + committed data-files.md wording override the brief's loose "(0.0,1.0)" phrase; Eq removal is the natural consequence of f64 payload; parity scanner requires all arms | orchestrator (agent) | JUSTIFIED |
| I2 | T4 gate wording "no C toolchain requirement beyond existing" relaxed to "cc+cmake acceptable": ureq 3 default TLS → rustls → aws-lc-rs/ring bring the workspace's first C build deps; accepted because the brief itself mandates "TLS via ureq default features", no rustls provider is pure-Rust, the machine has a C toolchain, and the full suite compiles+passes with it | orchestrator (agent) | JUSTIFIED |
| I3 | T7 accepted spec-consistent deviations: dispatch_requests became UiModel method (&mut self, &mut Inputs) and 6th Inputs field assign_close bridges X-close under the strict split | reviewer rulings: brief step 2 requires marker consumption/state writes impossible for free fn over &Inputs; view holds &UiModel immutably so model must stay sole writer of assign.open; both minimal and test-pinned | reviewer/orchestrator (agent) | JUSTIFIED |
| I4 | (C7) Model-download timing AMENDED: the ~458 MB fetch moves off core-start to FIRST classifier use (T11) — start-time fetching blocked the daemon handshake (5 s timeout, orphaned daemon, failed session) with a cold cache; observed live in the user's product test. Start keeps config lookup + unknown-id warning only. D24/D29 timing superseded | user approved scheduling the fix task; design detail agent's | user (approved) | JUSTIFIED |
| I5 | Handshake answer line carries store=<sha256-hex of canonical data-dir path>; interface refuses on store mismatch with a typed error, NEVER spawns (address held by a live phin daemon); PROTOCOL_VERSION stays 1; LockRecord untouched — closes the stale-lock cross-store hijack observed live (GUI/TUI analyzed the wrong store silently because the handshake echo proves only "a phin daemon", not "this store's daemon") | user approved scheduling the fix task (T12) after orchestrator explanation of the live hijack | user (approved) | JUSTIFIED |

## Plan amendments
### C1 - T2 (fact fix): end_to_end needed no expectation change (its scratch stores write their own categories.csv); the real breakage was core/tests/transport_lifecycle.rs pinned report-block shape (log line = child store's missing-categories warning), updated to progress×5|result + comment, no seed-suppression — reason: plan brief named the wrong test file; source: dev run 01MA0957F50NBRZZMHZNGMN2V5 (full suite green after fix); decider: developer finding, orchestrator amendment.
### C2 - T5 (fact fix): candle-nlp does not exist on crates.io (sparse-index 404); implemented with candle-core/candle-transformers/candle-nn 0.11.1 + tokenizers 1.0.0 per candle's own BERT example — reason: planning assumed a nonexistent crate name; source: dev run 01MA41Y1KD00N4R4ZC8NZW80PK; decider: developer finding, orchestrator amendment.
### C3 - T5 (fact fix): default model is BERT-architecture (config.json: model_type bert, type_vocab_size 2, absolute positions) with an XLM-R tokenizer — all-zero token_type_ids passed, verified by the ignored real-model test (D26 risk settled: candle CAN run it); brief's "xlm-roberta, no token type ids" superseded — reason: live config.json of the sha-pinned model contradicts the plan wording; source: same dev run; decider: developer finding, orchestrator amendment.
### C5 - T8 (fact fix): assign-categories marker must live on Invocation::verb (parse_invocation), not in parse_verb — reason: tui/src/model.rs consumes parse_verb's Ok(Command); a return-type change would break the TUI, and assign-categories is intentionally not a wire command; source: dev run 01MA4NMF7DE958WQBY5HSR4AJP test pin; decider: developer finding, orchestrator amendment.
### C6 - T6/T8 lifecycle scenario numbers: T8 brief's "2 imported transactions" contradicted its 3 named transactions + assigned 2 — implemented 3 rows (skip/pick/new); test store SEEDED with unique descriptions (no rule-learning interference); tables_of made pub — reason: internal brief contradiction + private-access impossibility; source: same dev run; decider: developer finding, orchestrator amendment.
### C4 - T6 (fact fix + rulings): brief step 2 vs step 6 contradiction — reserved name `unknown` refused as invalid-parameter (step 2 wins), unknown-category reserved for invalid parent path; duplicate clash skips only the identical row (idempotence); CLI year is a --year=YEAR flag per repo convention; year echoed when given — reason: internal brief contradiction + repo conventions dominate the shorthand; source: reviewer rulings (a)(b)(c) run 01MA4EXZQJCDH8KYJ426GWJFR2; decider: reviewer/orchestrator.
### C7 - D24/D29 timing amended (product test, I4): "download at core start" → "fetch at first classifier use"; start keeps unknown-id warning only; docs re-worded in T11's commit — reason: live handshake failure (5 s timeout + orphaned daemon) with cold cache; source: orchestrator reproduction; decider: user approved the fix task (T11).

## User review log (implementation)
<!-- No checkpoints by D25: user tests the finished product. No barrier entered this run. -->

## Handoff (final)
All 10 tasks DONE; one dev/review cycle each except dev gen-2 continuations on T5/T6 (model-garbled gen-1, same session resumed). 0 prototype/review barriers (D25). Decisions I1-I3 + reviewer-accepted ruling sets on T6/T7/T9/T10. Amendments C1-C6. 12 commits incl. plan commit on branch missing_categories. Final gates cargo test --workspace + cargo fmt --all -- --check green at every commit.

### Post-plan product test (cycle 2)
User product test surfaced two defects + one user-side cause (empty store):
1. Start-time model download blocks daemon handshake (fixed by T11, I4/C7).
2. Stale `state/core.lock` + OS port reuse let an interface connect to a foreign store's daemon — handshake echo has no store identity (fixed by T12, I5).
3. User's launch store (`target/debug/`) had no `transactions.csv` — empty table is correct behavior, not a defect. Reproduction store: `/home/tom/phin-teststore/` (6 tx, classifier configured, 458 MB cache warm).
