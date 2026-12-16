---
type: plan-task
title: Docs — decision model, local-only refinement, categories write contract
id: T1
---
Plan: [02_plan.md](./02_plan.md)
# T1 - Docs: decision model + local-only amendment

**Depends on:** -
**Provisional until:** -
**Size:** 2 files, markdown-only (~120 doc lines) — docs are the source of truth and must lead the implementation.
**Why:** AGENTS.md mandates the architecture docs stay current and the user (D22) approved the amendments; every later task builds against this wording.
**Current state (verified):**
- `doc/architecture/architecture.md`: local-only rule `:36` ("Local only | Nothing leaves the user's computer; no cloud, no account, no server."), `:59` ("Currently no external parts outside the user's computer are planned."), deployment view `:285` ("One machine, one user, no network."), purity `:243` ("Classification is *not* stored; it is derived on every read from `rules/` plus `overrides.csv`."), `:321-323` ("## Classification is Derived, never Stored — The category of a transaction is a pure function of (transaction, rules, overrides)."), R003 `:13`, R004 `:14`, pipeline `:83`, domain/data-store blocks `:212-216`, rules-as-text `:325-327`, risk table `:445`.
- `doc/architecture/data-files.md`: append-only section `:46-59` (categories.csv bullet `:53-54`: "`categories.csv` and `rules/*` are directly editable (rewritten by hand; only `rules/90-learned.txt` is appended by the core)"), categories.csv spec `:121-130`, rules `:132-151`, `state/` table `:153-158`, generated documents `:160-167`, configuration section `:169-201` (key list `:171-175`).
**Already done / do not redo:** no prior LLM/classifier wording exists (verified by exhaustive grep — do not look for it). Do NOT touch `doc/architecture/core-protocol.md` — its command table is pinned by a parity test and updates in T6.
**Files:**
- Modify: `doc/architecture/architecture.md` (sections around `:36`, `:59`, `:212-216`, `:243`, `:285`, new subsection near `:321-327`)
- Modify: `doc/architecture/data-files.md` (categories.csv bullet `:53-54`; new `models/` subsection after `state/` `:153-158`; configuration key list `:171-175`)
- Read first: both files end-to-end; `doc/architecture/core-protocol.md` only for style reference.

**Interfaces:** none (docs only).

**Implementation brief:**
1. architecture.md — refine the Local-only constraint (row `:36` + `:59` + `:285`): keep the principle, add the single exception: model weights for the optional decision model are downloaded once from a built-in, hash-pinned registry; no user data ever leaves the machine; all inference runs locally on the user's CPU. Use the table/wording style already present.
2. architecture.md — classification: amend `:243` and `:321-327` to: pure function of (transaction, rules, overrides) plus, optionally, a configured sentence-embedding decision model as the fourth input; precedence override > rules > model (only when its best score reaches the configured threshold) > unknown; model output is derived on every read and NEVER stored (R003 survives); `set-category` keeps learning rules (R004 unchanged). Add one new component/block (match the style of `:212-216`) named "Decision Model" (or Classifier) describing: optional, local CPU, multilingual sentence encoder, category-name embeddings, threshold gate, cache in `models/`.
3. architecture.md — mention the two new data surfaces in the data-store block (`:216`): `categories.csv` now seeded/appended by the core, and `models/` cache.
4. data-files.md — amend `:53-54`: categories.csv is still directly editable, and the core may now (a) write the starter set when the file is absent, (b) append a row via the `add-category` command; it is NOT append-only (older rows never rewritten by core).
5. data-files.md — new subsection `### models/ — cached model weights, machine state` right after the `state/` table (`:158`): contents `models/<registry-id>/` holding exactly the registry's files (`config.json`, `tokenizer.json`, `model.safetensors`); written atomically (temp+rename), sha256-verified against the built-in registry; deleting the directory loses only regenerable downloads; state the pinned default `sentence-transformers/paraphrase-multilingual-MiniLM-L12-v2`.
6. data-files.md — configuration section (`:169-201`): add the two keys `classifier.model` (string, absent ⇒ no decision model — D17) and `classifier.threshold` (float in (0,1], default 0.4); note unknown/absent semantics: absent model key ⇒ rules+overrides only; unknown model id ⇒ warning and rules-only.

**Pinned decisions:** D21 (no LLM/cloud), D29/D24 (registry + sha pinning + download-on-start), D30 (precedence and never-stored), D17 (config absent ⇒ off), D18 (0.4 default).
**Edge cases / failure modes:** wording must not promise "always classified" — the model is optional and gated by threshold; keep the risk-table row at `:445` intact (model adds no learned-rule risk); do not touch the command tables anywhere.
**Tests / acceptance criteria:** no code tests; acceptance: `cargo test --workspace` stays green (it reads docs — `proto/src/commands.rs:740` parity test must still pass because core-protocol.md is untouched); reviewer checks wording against decisions D15-D30.
**Success check:** `cargo test --workspace && cargo fmt --all -- --check` green; `git diff --stat` shows only the two architecture docs.
**Review focus:** does the amended local-only wording preserve "all computation local"? is the precedence sentence identical to D30? does data-files.md still read as the on-disk source of truth (no implementation detail leaks)?
**Out of scope:** core-protocol.md, plugin-protocol.md, any code.
**References:** findings above; user issue text in 00_task.md.
