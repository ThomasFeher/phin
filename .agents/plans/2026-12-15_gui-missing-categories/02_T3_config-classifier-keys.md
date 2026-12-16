---
type: plan-task
title: phin.toml keys classifier.model and classifier.threshold
id: T3
---
Plan: [02_plan.md](./02_plan.md)
# T3 - Config keys classifier.model/threshold

**Depends on:** T1 (data-files.md key list already names the keys)
**Provisional until:** -
**Size:** ~220 production LOC + ~150 test LOC, 2 files — one resolver + one refusal arm, copies the proven nested-key pattern.
**Why:** D16/D17/D18 — the decision model must be configurable with a sensible default; absent ⇒ ML off. Everything downstream (T4 download, T5 scoring) reads these keys.
**Current state (verified):**
- Config is `phin.toml` in the data dir only (`transport_cfg.rs:117,374,533,710,786`; forbidden env fallback data-files.md:176-178). Parser `basic_toml::from_str::<Map<String,Value>>` at `:393,558,728,808`; nested-key pattern with dotted complaint names at `:568-650`; int-key skeleton `:404-445`; private getters `text_of:458-479`, `int_of:483-508`; array-of-strings pattern `:738-761`.
- `ConfigIssue` enum `:274-347` (`WrongType(String)`, `PluginsNotStrings`, …); refusal text `core/src/main.rs:200-233`, stderr-and-continue `main.rs:311`; per-command warn-and-continue pattern `analysis_work.rs:500-503,533-539`.
- Unknown root keys are silently ignored (no deny pass) — do not change that.
- Cross-renderer refusal parity test exists: `tests/tests/config_renderer_parity.rs`.
**Already done / do not redo:** config plumbing patterns exist — copy them, do not build a new config framework; no `classifier` key exists anywhere yet.
**Files:**
- Modify: `core/src/technical/transport_cfg.rs` (key constants, resolver, `ConfigIssue` arms)
- Modify: `core/src/main.rs` (one `config_refusal_text` arm)
- Read first: `transport_cfg.rs:98-175` (key constants), `:404-508` (getter patterns), `:532-650` (nested table pattern), `:274-347` (ConfigIssue)

**Interfaces:**
- Produces:
  - consts: `CLASSIFIER_KEY: &str = "classifier.model"`, `CLASSIFIER_TABLE_KEY: &str = "model"`, `CLASSIFIER_SECTION: &str = "classifier"`, `THRESHOLD_KEY: &str = "classifier.threshold"`, `THRESHOLD_TABLE_KEY: &str = "threshold"`, `DEFAULT_THRESHOLD: f64 = 0.4` (D18).
  - `pub struct ClassifierConfig { pub model: Option<String>, pub threshold: f64 }` (model None ⇒ ML off, D17).
  - `pub fn classifier_or_default(data_dir: &Path) -> (ClassifierConfig, Vec<ConfigIssue>)` — absent file ⇒ `(ClassifierConfig{model:None, threshold:DEFAULT_THRESHOLD}, [])` on `NotFound` only; `NotReadable`/`NotTOML` reuse existing issue kinds.
  - New `ConfigIssue` variants (add at the end of the enum, doc-style like the siblings): `ThresholdOutOfRange(f64)` and reuse `WrongType("classifier.model")` / `WrongType("classifier.threshold")` for type errors.
- Consumes: existing `text_of` + a new private `fn real_of(fields:&Map<String,Value>, key:&str, complaint:&str, issues:&mut Vec<ConfigIssue>) -> Option<f64>` mirroring `int_of:483-508` (accepts `Value::F64` AND integral `F64`/int64 forms: parse via `as_f64()`).

**Implementation brief:**
1. Resolve `root.get("classifier")` → must be an object else `WrongType("classifier")`; read `model` via `text_of(section,"model",CLASSIFIER_KEY,&mut issues)`; read `threshold` via `real_of(section,"threshold",THRESHOLD_KEY,&mut issues)`; if `threshold` present and not in `(0.0, 1.0)` push `ThresholdOutOfRange(value)` and drop it (keep default). One lookup path serves both `[classifier]` table and `classifier.model` dotted spelling (same as the `core` table test at `:1721`).
2. `classifier_or_default` returns defaults when the section is absent — mirror `idle_timeout_or_default:374`'s structure exactly (only `ErrorKind::NotFound` defaults).
3. `core/src/main.rs:200-233`: add arms for `ThresholdOutOfRange(v)` → `"the classifier threshold {v} is refused: expected a value greater than 0 and lower than 1"`.
4. Wire the resolver into the SAME startup warning sites as the other config readers (`main.rs` daemon ~`:311` region) so a malformed classifier section produces the stderr warning and the daemon continues (rules-only mode).
5. Do NOT consume `ClassifierConfig` anywhere else in this task (T4/T5 do).
**Pinned decisions:** D17 (absent ⇒ off), D18 (0.4 default), D24 (unknown model id handled later in T4, not here).
**Edge cases / failure modes:** `model = 42` (wrong type) → `WrongType("classifier.model")`, ML off; `threshold = "0.4"` string → `WrongType`; `threshold = 0.0` → `ThresholdOutOfRange(0.0)` + default; empty string `model = ""` → treat as absent (off); `threshold = 1.0` is valid (perfect scores only), `>1.0` refused.
**Tests / acceptance criteria (unit tests in transport_cfg.rs module test area):**
- `no_classifier_section_yields_model_none_and_default_threshold` (0.4).
- `[classifier]` table spelling and `classifier.model` dotted spelling resolve identically (mirror test `:1721` style).
- `a_non_string_model_is_refused` asserts `WrongType("classifier.model")`.
- `threshold_out_of_range_is_refused_and_default_applies` asserts `ThresholdOutOfRange(0.0)` + `threshold == 0.4`.
- refusal parity: if `tests/tests/config_renderer_parity.rs` covers config refusals with fixtures, add a classifier fixture mirroring the existing ones; at minimum its existing expectations must stay green.
**Success check:** `cargo test --workspace` green; `cargo fmt --all -- --check` clean.
**Review focus:** NotFound-only defaulting (unreadable file must NOT default-silently); dotted vs table spelling single path; threshold range `(0.0,1.0)` exclusive/`1.0` included; no new framework.
**Out of scope:** model registry/ids (T4), inference, CLI/GUI display.
**References:** `transport_cfg.rs:98-175,274-347,404-508,532-650,1721`; `core/src/main.rs:200-233,311`; `analysis_work.rs:500-503`.
