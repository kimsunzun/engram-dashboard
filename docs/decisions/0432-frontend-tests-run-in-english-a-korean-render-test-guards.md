# ADR-0432: Frontend tests run in English; a Korean-render test guards hard-coded text; test files lose the Hangul-check exemption

- Status: Accepted (2026-11-30, basis: user 2026-11-30 + S44 PRD/TRD review PASS)
- Related: Amends ADR-0383 (decisions 5 and 6 on frontend tests) · ADR-0372 · ADR-0373 · `docs/process/S44-tests-english/trd.md`

## Context
ADR-0383 decision 6 kept the frontend tests pinned to `ko` and decision 5 let Korean stand anywhere in frontend test files outside comments, titles and `console.` lines. English is the source language (ADR-0372) and the app boots in English, so the tests assert the translation instead of the source. The user asked whether the test text needs to be Korean at all (2026-11-30, 「이게 한글일 필요 있음?」) and chose English. The Korean default also did one useful job: a component that hard-coded English text instead of calling `t()` failed its Korean assertion. Nothing else in the repository catches that (no lint rule for JSX literals; `check-hangul.mjs` only flags Hangul).

## Decision
1. Frontend tests run in English: `src/i18n/vitest.setup.ts` sets `en` and `<html lang="en">`. A test that needs Korean sets it and restores English.
2. Assertions on UI text use the `en.ts` values. Korean stays only where Korean is the subject of the test: the i18n machinery and language-switch cases, the Korean tables, old saved files with Korean words, multi-byte fixtures, and the legacy Korean wire marker.
3. A test that checks that nothing changed or nothing was called after a language change applies a language different from the one it starts in.
4. One Korean-render guard test replaces the hard-coded-text check: it renders a fixed list of surfaces and states in Korean and fails when visible text, `aria-label`, `title` or `placeholder` equals an `en.ts` value that differs from `ko.ts` (or contains a static piece of such a value with placeholders). Coverage is limited to that list.
5. Frontend test files lose the Hangul-check exemption (ADR-0383 decision 5): Korean kept in tests carries `hangul-ok` like other code.

## Rejected alternatives
- Keep the tests in Korean (ADR-0383 decision 6 as written) — tests check the translation, not the source, and need a Hangul-check exemption; the user chose English (사용자 직접 기각, 2026-11-30).
- A JSX-literal lint rule instead of the guard test — the repository has no root ESLint config; a literal rule also flags non-UI strings (class names, ids, test ids) and needs an allowlist of its own.
- Run the whole suite a second time in Korean — the converted assertions expect English, so a Korean run needs a second expected value per assertion.

## Rationale
- User decision 2026-11-30 (chat).
- S44 PRD/TRD review (light, Claude; round 1 also one codex pass) PASS at edition 3 — `docs/process/S44-tests-english/trd.md`.
- Scout count 2026-11-30: 34 frontend test files held Hangul; no hard-coded Korean in components; the shell default language is English.

## Consequences / invariants
- New UI text in a component goes through `t()`; the Korean-render guard catches hard-coded English only on the surfaces it renders — a new surface that matters is added to its list.
- Korean in a frontend test file needs `hangul-ok` (or a `hangul-ok-begin`/`-end` block) or CI `gates` fails.
- A language-switch test starts from English and switches to Korean.
