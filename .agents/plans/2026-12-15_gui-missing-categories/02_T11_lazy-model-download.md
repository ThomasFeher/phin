# T11: Lazy model download at first classifier use

Plan run: `2026-12-15_gui-missing-categories` — follow-up after the user's product
test. Product decision D24/D29 timing AMENDED (amendment C7): the fetch moves off
the core-start critical path.

## Why

With `classifier.model` configured and a cold `models/` cache, the start-time
ensure hook (T4) runs the ~458 MB download BEFORE the daemon answers the
handshake line: the launching interface times out after 5 seconds, the session
dies, and the still-downloading daemon is orphaned (observed live: the user's
product test failed exactly this way). Startup must not block on network.

## Scope

- `core/src/main.rs`: the startup hook (daemon and pipe paths, added by T4)
  keeps the cheap parts — config lookup, unknown-id warning, config-issue
  rendering — but NO longer fetches. Remove the start-time `ensure_model*`
  call. Do NOT remove `model_store`'s API.
- `core/src/protocol/analysis_work.rs` (`classifier_for`): before
  `Classifier::load`, call the model-store ensure with the PRODUCTION fetcher;
  download progress goes to the warn/log channel (so GUI event rows and stderr
  show it), then load from cache as today. If ensure or load fails: the SAME
  warn-once + rules-only semantics as today (one WARN line per session,
  `classifier: ` prefix, exact text of the store's complaint). Make the fetch
  injectable for tests (e.g. expose `ureq_fetch` from `model_store` as `pub`,
  and have `classifier_for` take a session-settable seam like the existing
  `classifier_test` seam, or a dedicated `classifier_fetch_test` seam — dev's
  choice, documented in 03_impl.md).
- Docs (in this commit): `doc/architecture/data-files.md` — the `models/`
  section and the config section's "Fixed here" paragraph currently say the
  core downloads at START; change to: checked/complete cache at first
  classifier use, fetched then, one-time cache; the start keeps only the
  unknown-id warning. `doc/architecture/architecture.md` "Optional Decision
  Model": the one-time download sentence's timing → first classifier use, and
  the note that startup never fetches (handshake stays fast). Keep every other
  sentence's meaning.

## Acceptance

- A test: startup with configured model + missing cache performs NO network
  (no fetch call recorded); the first classifier-using analysis DOES call the
  fetcher (injected fake), then classifies; a failing fake fetch ⇒ one WARN
  line + rules-only result — so the existing warn-once test moves from
  `AnalysisWork::new` to the first-use path.
- Update every existing test that asserted start-time fetching (T4 lifecycle/
  unit tests: `ensure_model*` unit tests stay; only start-hook assertions
  change).
- `cargo test --workspace`, `cargo fmt --all -- --check`.

## Do not

- Do not change config keys, classifier rules, or the download API surface of
  `model_store` beyond making the fetcher injectable/pub.
- Do not touch the pipe path's config-issue rendering.
