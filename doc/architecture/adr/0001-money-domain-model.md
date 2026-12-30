# ADR: Money domain model — value-only print + explicit currency

Money was an `i64` minor-unit count plus a separate `currency: String` field on `Transaction`, and the canonical printer `money::print` hardcoded the ` €` suffix even though it took no currency — an implicit fixed currency that surprised readers and printed the wrong unit for non-EUR records. The gate decision (D1): introduce a `Money { amount: i64, currency: String }` domain type in `core::domain::money`, make `print` value-only (`-1.234,56`), add `print_with_currency` for value + explicit unit (`1.234,56 €` for EUR/empty, `12,34 USD` otherwise), and migrate `Transaction` to hold `Money`. The canonical layout A numeric form, the wire protocol (integer minor-unit cells), the CSV data files, and the content-hash ids are all unchanged; the currency-aware output is display-only and never parsed (the value-only `print` output remains parseable — marker-less layout A, executed-verified, `core/src/domain/money.rs:236-240`).

## Considered options
- Caller-side suffix logic (format with `print`, then string-swap the unit) — rejected: duplicates unit logic across ≥3 crates, fragile string surgery, violates the "money formatted exactly once by the canonical formatter" convention (`cli/src/render.rs:36-38`).
- Extending `print`'s signature with a currency parameter — rejected: breaks 10 call sites + pinned tests for no benefit.
- Additive display-side `Money` without the `Transaction` migration — rejected by the user: currency values should get a proper domain model, not a display wrapper (D8 folded the migration into this plan).

## Consequences
- `print`'s goldens change to value-only; every display consumer switches to `print_with_currency` (default ` €` where no record currency exists — analyze tables, graph axes/tooltips, events log, mail annotations).
- The importer round-trip (parsers → `from_parts` → `money::parse`) is unaffected: marker-less layout A is accepted by `parse` (executed-verified; pinned `core/src/domain/money.rs:236-240`), so the three bank parsers need no change.
- `Transaction` holds `Money`; ~17 production field-read sites + 51 test functions update mechanically; ids stay byte-identical (the sha256 payload over amount+currency is unchanged, `core/src/technical/id.rs:75-108`).
- Wire protocol, data files, and id hashing are unchanged — the migration is in-memory only; multi-currency remains a provisional data/domain decision (`doc/architecture/architecture.md:436-438`).

Source: .agents/plans/2026-12-29_gui-money-formatting/ (local scratch), D1
