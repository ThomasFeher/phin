# T14: GLS Kontokorrent statement reader (built-in importer)

Plan run: `2026-12-15_gui-missing-categories` — third follow-up, user-approved
("yes, implement GLS importer").

## Why

The user's real store (`/home/tom/src/phin_test/2025/`, 12 GLS monthly PDFs,
~1080 transactions) imports with `added=0`: the two built-in readers parse the
fixture layouts A/B only. No reader accepts the GLS Kontokorrent layout, so
the real data never reaches the classification pipeline at all.

## Reference material (live, use it)

Real statements: `/home/tom/src/phin_test/2025/1146286800_2025_Nr.*.pdf`
(pdftotext -layout works; DO NOT commit copies of these — real bank data).
Observed layout (`-layout` output):

- Header block: `GLS Gemeinschaftsbank eG`, `44774 Bochum …`, `www.gls.de`,
  `Kontokorrent`, `EUR-Konto`, `Kontonummer 1146286800`, `Kontoauszug`,
  `erstellt am DD.MM.YYYY`, IBAN line, account holder address block, and a
  `Bu-Tag / Wert` column header pair.
- Transaction start line: `^\s*DD.MM. DD.MM. <Buchungstext> [PN:<num>] …`
  with the amount at line end `<amount> S` or `<amount> H` (German money
  `1.234,56`; S = debit/Soll, H = credit/Haben).
- Continuation lines (until next start line or page break marker): recipient
  and usage text, wrapped mid-word (`…Eink\nauf bei…`), several lines.
- Skip lines: `Übertrag auf Blatt N` + running total, `alter Kontostand vom
  DD.MM.YYYY` + total, footer debris (`4967`, `000`, `K00082341`, `5M`,
  `Bitte beachten Sie die Hinweise …`), repeated page header blocks, page
  numbers.
- Full observed Buchungstext vocabulary (counts across the 12 statements):
  Kartenzahlung girocard (448), Basislastschrift (427), Kartenzahlung Debit
  MC, Dauerauftragsbelast, Überweisungsgutschr., Überweisungsauftrag,
  Lohn/Gehalt/Rente, Auszahlung girocard, Anlage, Abschluss lt. Anlage 1,
  Steuererstattung *, Retouren, Dividende Mitglied.
- Dates are `DD.MM.` ONLY (both columns) — year must be inferred: the
  statement's period is derivable from `alter Kontostand vom DD.MM.YYYY`
  (start) and the file/name context (`Nr. 001 … vom 2025-02-01` per the
  filename, `erstellt am DD.MM.YYYY`). Roll the year BACK when a date appears
  after the period end (e.g. December rows in a January statement), never
  forward. Document the chosen rule in code comments and pin it with tests.

## Design (pinned)

- New module `core/src/technical/parse_bank_gls.rs` following
  `parse_bank_a.rs` EXACTLY in shape: built only on `pdf_text`, typed
  per-line warnings (`BankRowWarning` shape), never panics, `from_parts`
  constructor, `transaction_base_id` provisional ids (NO occurrence suffix),
  `counterparty` EMPTY (Phase-4 rule, user decision I2), German money via
  `domain::money`, dates via `domain::date`.
- Register as a third built-in statement reader in `importer_host`
  (`BuiltInStatementImport` area): probe by CONTENT MARKER — the GLS marker
  `GLS Gemeinschaftsbank eG` must be such that bank A and bank B statements
  still probe `Unsupported` for it and GLS statements probe Unsupported for
  A/B (marker tests!).
- `description` = the joined continuation lines (collapse wrapped word
  fragments the way the A/B readers do for multi-line descriptions — mirror
  their joining rule; single space, no hyphen re-hyphenation).
- Date rule: DD.MM. + inferred year (see above); `Bu-Tag` column is the
  transaction date (`Wert` ignored, document it).

## Fixture + tests

- `testdata/generate.py`: ADD a synthetic GLS-style statement generator
  (same deterministic pattern; bank_a/b fixtures UNCHANGED byte-for-byte);
  emit `testdata/gls.pdf` (~12 rows covering at least: Basislastschrift S,
  Kartenzahlung girocard S, Überweisungsgutschr. H (income), Lohn/Gehalt/Rente
  H, Dauerauftragsbelast S, a multi-line wrapped description, one row with a
  warning-inducing line, December rows inside a January statement for the
  year-roll rule, an `Übertrag auf Blatt 2` line, a repeated page header).
  Update `testdata/README.md`.
- Unit tests in `parse_bank_gls.rs` against the fixture's extracted text
  (embedded sample) + marker tests in `importer_host` (A/B not GLS, GLS not
  A/B).
- Lifecycle: import `testdata/gls.pdf` into a scratch store → exact added
  count, income/expense signs, description joining, year rolls, warnings
  named by line. Scratch hygiene per existing pattern.
- Gates: `cargo test --workspace`, `cargo fmt --all -- --check`.

## Docs (same commit)

`doc/architecture/architecture.md` "Import & Extraction": two built-in
statement readers → three, naming the GLS reader and its content marker;
`doc/architecture/data-files.md` if it names the readers anywhere (grep).

## Acceptance beyond tests (orchestrator, after commit — not your job)

Import of the user's real 12 PDFs lands `added > 0` and the statements flow
through analyze + classifier.

## Do not

- Do not commit anything from `/home/tom/src/phin_test/2025` (real data).
- Do not change bank A/B parsers, their fixtures, or their tests.
- Do not implement counterparty recognition (Phase-4 rule).
