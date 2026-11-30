# S43 — ADR format and file names in English

The ADR scaffold, parser tokens and index that `adr.mjs` writes are Korean (`- 상태:`, the status vocabulary, the section headings, the partial-supersede stamp, the index header), and 338 ADR files plus `launch/빌드.bat` · `launch/실행.bat` have Korean file names. S33 left both for a script-only batch at the end (`docs/process/S33-english-translation/plan.md` 「Scope」). This topic adds an English format to `adr.mjs`, converts every existing ADR and the index to it, renames the Korean-named files and fixes their inbound references.

- Canonical ADRs: ADR-0372 (English is the source language), ADR-0383 (CI Hangul check).
- TRDs: `trd.md` — draft.
