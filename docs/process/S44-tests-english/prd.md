# S44 PRD — frontend tests assert English

- **Status:** approved — user 2026-11-30 (「이게 한글일 필요 있음?」 → English · 「쭉 진행」).

## 1. What · why

`src/i18n/vitest.setup.ts` sets every frontend test to Korean, so tests assert Korean UI text although English is the source language (ADR-0372 · ADR-0373) and the app boots in English. The Korean assertions are a leftover from the Korean-only era; they keep Hangul in code (each needing the test exemption of the Hangul check) and test the translation instead of the source.

## 2. Scope / non-goals

- In: the test default language → English; frontend test assertions on UI text → the `en.ts` values; Korean used as plain test data → English; tests that switch language flipped to start from English; shell Rust tests that use Korean where English would do → English; a Korean-render guard test replacing the hard-coded-text check the Korean default gave; the Hangul check's frontend-test exemption removed; a new ADR amending ADR-0383 decisions 5 and 6.
- Out: tests whose point is Korean (the i18n machinery, the Korean table, old saved files with Korean words, multi-byte fixtures, the legacy Korean wire marker); `ko.ts` itself; app code.

## 3. Requirements

- R1 Tests run in English by default; a test that needs Korean sets it and restores English.
- R2 Every converted assertion still checks the same thing — no assertion becomes vacuous. Negative checks are rebuilt from `en.ts` values; one with no English equivalent is dropped only when a positive exact-value assertion already covers it, and named in the commit body.
- R3 Korean remains only where §2 Out applies.
- R4 No test lost: test names compared before/after; additions (the guard) listed.

## 4. Acceptance criteria

- AC1 `npm test` green; baseline (130 files · 2884 tests on 2026-11-30 master) plus the listed additions, no name lost.
- AC2 Touched shell Rust tests green.
- AC3 `node scripts/check-hangul.mjs` passes; Hangul lines in `src/**/*.test.*` drop to the §2 Out set.
- AC4 Mutation sample: changing an `en.ts` value used by a converted assertion makes that assertion fail; a hard-coded string in a component makes the Korean-render guard fail.

## 5. Open decisions

None for the user.

## 6. Risks

- A negative assertion left in Korean passes vacuously — R2, checked in review.
