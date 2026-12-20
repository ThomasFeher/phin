# T16: GLS statements with spaced-out text layers + silent unsupported files

Plan run: `2026-12-15_gui-missing-categories` — fifth follow-up, found by the
orchestrator's full-store acceptance (T14/T15 merged). User impact: half of
their real statements (files Nr.007-012 of 12) import as `added=0` with NO
explanation.

## Observed (real data, /home/tom/src/phin_test/2025/)

- Files Nr.001-006: import fine (74..93 rows each).
- Files Nr.007-012: `added=0`, no warning, no error. Their text layer differs:
  `pdftotext -layout` shows every word spaced out (`G LS G e m e in s c h a f
  ts b a n k e G`, `B u - Ta g` style) — the PDF font/encoding differs from the
  first six. Some structural lines (transaction starts `01.07. 01.07.
  Basislastschrift PN:931`, `erstellt am 31.07.2025`) survive readable.
- Probe marker `GLS Gemeinschaftsbank eG` therefore never matches → every
  built-in importer says Unsupported → the file contributes 0 rows SILENTLY.

## Required work

1. **ROOT-CAUSE FIRST (dev)**: extract Nr.007-012 text with phin's OWN
   `pdf_text` (not pdftotext) — dump it (write to /tmp, not the repo) and find
   what the extractor actually produces; pdftotext and pdf_text may differ.
   The fix design follows from that dump.
2. **GLS reader tolerance**: the reader must recognize and parse
   letter-spaced variants of its anchor structures — at minimum the content
   marker, the `Bu-Tag`/`Vorgang` region and the period anchors — via
   normalization (e.g. marker/keyword matching with all whitespace removed,
   compared against a whitespace-stripped copy of each line) WITHOUT loosening
   the row-start grammar where spacing carries meaning (amount token + S/H
   letter). Keep false-positive safety: bank A/B statements must NOT parse as
   GLS (the three-way marker test must stay green — with normalization too!).
3. **Silent skips become visible**: the import pipeline emits ONE log/warn line
   per file that NO configured importer accepted (naming the path); files a
   reader rejects with per-line warnings keep today's behavior. Protocol
   stance: log event, no new error code, no schema change.
4. Fixtures + tests: a letter-spaced GLS variant (synthetic — extend
   generate.py, e.g. `gls_spaced.pdf`) end-to-end through the real import;
   normalization unit tests; marker-exclusion tests re-verified under
   normalization; the unsupported-file warning pinned (existing suite asserts
   counts — extend honestly).

## Acceptance (orchestrator after commit)

Full 12-file re-import of `/home/tom/src/phin_test/2025`: every file lands
rows (or names a reason), total rows ≈ real transaction count (~1,080
candidates minus dedup/warnings — dev reports the exact expected numbers from
the /tmp dumps first), exit 0.

## Do not

- No real data in repo; bank A/B untouched; protocol schema/version stable.
