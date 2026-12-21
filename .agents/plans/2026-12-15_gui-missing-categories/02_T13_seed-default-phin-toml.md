# T13: Seed a default `phin.toml` when the store has no config at all

Plan run: `2026-12-15_gui-missing-categories` — second follow-up after the
user's product test round 2, user-requested.

## Why

The user's own store (`/home/tom/src/phin_test/2025/`) has no `phin.toml`.
D17 semantics (`absent ⇒ off`) mean the classifier never runs there, and with
no `rules/` either every import lands in `unknown` — the product looks dead.
The user asked: seed a DEFAULT config file into a store that has no config at
all, mirroring how T2 seeds `categories.csv`.

## Design (pinned)

- **Where**: the interface session open — `cli::session::Client::open`
  (cli/src/session.rs), the SINGLE choke point every interface passes through
  (gui/src/main.rs:54, tui/src/main.rs, cli/src/main.rs all call it). Core
  itself stays untouched, so core/transport/lifecycle tests and their scratch
  stores do NOT get seeded (they would enable a 458 MB model fetch).
- **When**: BEFORE `transport::connect_or_spawn` (the spawned daemon reads
  config at start; the seed must be visible to it).
- **What**: if `<data dir>/phin.toml` does NOT exist, write the default file
  atomically (temp-file + rename via `core::technical::fs_atomic::write_atomic`
  — it creates missing parent dirs). If it exists: do nothing, ever (no
  overwrite, no touch).
- **Default content** (must parse cleanly under the strict config grammar —
  only KNOWN keys): header comment lines, then

  ```toml
  [classifier]
  model = "sentence-transformers/paraphrase-multilingual-MiniLM-L12-v2"
  threshold = 0.4
  ```

  with short `#` comments explaining what each key does and that the download
  happens once at the first classifier-using analysis. Exact id = the
  built-in default from `model_registry` (reuse the constant, do not
  duplicate the string if a constant exists).
- **Write failure** (unwritable store dir): report ONE warning to stderr and
  CONTINUE opening the session — a failed seed must never kill an interface;
  semantics then stay today's (`absent ⇒ off`).
- **Docs (same commit)**: `doc/architecture/data-files.md` config section:
  `phin.toml` is SEEDED by the interface at session open when ABSENT, with the
  commented defaults above; an EXISTING file is never rewritten; `absent ⇒
  off` (D17) now only happens when the file exists but names no model, or
  when seeding failed. `doc/architecture/architecture.md`: interface-start-up
  bullet next to the categories.csv seeding wording (T2 style).

## Acceptance

- cli unit/integration tests: open on a scratch store WITHOUT phin.toml
  creates the file; its content parses via `transport_cfg` and resolves to
  classifier ON with the default id + threshold 0.4; an existing file is NOT
  touched (marker content preserved); store dir absent is created.
- A test pins the seed happens BEFORE the connect/spawn ordering (e.g. by the
  seeded-file observable at the time the daemon started by that same open
  reads config — or ordering assertion in code comment + unit test of the
  seed helper).
- `transport::connect_or_spawn` signature/behavior unchanged.
- `cargo test --workspace` green; `cargo fmt --all -- --check` clean.

## Do not

- Do not seed from core (daemon or pipe) — interface-side only.
- Do not seed `rules/`, `overrides.csv`, `state/`, or any other file.
- Do not change config key grammar or D17 semantics for EXISTING files.
