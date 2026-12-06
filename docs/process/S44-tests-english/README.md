# S44 — frontend tests assert English

`src/i18n/vitest.setup.ts` forces every frontend test into Korean, so about 380 assertion lines in ~22 test files expect Korean UI text although English is the source language (ADR-0372 · ADR-0373). This topic switches the test default to English and rewrites those assertions to the `en.ts` values; tests that exercise the language switch keep their explicit Korean. Shell Rust tests that assert Korean tab words are checked in the same topic.

- Canonical ADRs: ADR-0372, ADR-0373.
- TRDs: `trd.md` — Implemented.
