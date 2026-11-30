# S44 TRD — frontend tests assert English

- **Status:** edition 1 · 2026-11-30 · canonical ADRs: ADR-0372 · ADR-0373 · ADR-0383.
- PRD: `prd.md`. Reference files changed: `docs/reference/structure/i18n.md` only if it states the test language (check).

## 1. Facts (scout 2026-11-30, master b5a057d7)

- Baseline `npx vitest run`: 130 files · 2884 tests green.
- 44 frontend test files + `src/lab/terminal/fixtures.ts` hold Hangul. No hard-coded Korean in components — every Korean expected UI string is a `ko.ts` value or an interpolation of one; the key → en mapping is mechanical (some Korean words map to several keys: pick by the component's key).
- About 14 files switch ko→en and restore `setLanguage('ko')` in `afterEach`/`finally`; `index.node.test.ts` asserts the setup made Korean; `index.test.ts` "UI language" cases assume `ko` is current.
- Vacuous-pass risks: weekday guards `/[일월화수목금토]/`, `/로그아웃|API 키|한도가 없는/`, `/리셋|뒤|↻/`, `/분 전|방금/`, `not.toContain('리셋' | '뒤' | '갱신 중' | '되돌릴 수 없')`, many `queryByText('<ko>')).toBeNull()` (ViewLayoutRenderer, AgentList, usageFormat, UsageSlot, RestoreModal).
- `usageFormat.test.ts` compares with a hard-coded `'ko-KR'` Intl formatter.
- Shell: default `Lang::En`; every Korean-asserting Rust test sets Korean explicitly.
- `check-hangul.mjs` exempts non-comment, non-title text in `src/**/*.test.ts(x)`; elsewhere `hangul-ok` marks.

## 2. Design

- `vitest.setup.ts` → `setLanguage('en')` (comment rewritten). Restores in tests go back to `'en'`; switch tests start from English and switch to Korean where they used to switch to English (the switch is still tested both ways where it was).
- Category (a) UI text: replace with the `en.ts` value of the same key (or the same interpolation in English). Substring checks (`StateFileNotice`) pick an English substring of the same message part.
- Negative and regex checks: translate to the English words the en table produces (e.g. weekday guard → English weekday names/abbreviations as `formatClock` / the en table could emit them; `'리셋'` → the en word of the same key). Each must be able to fail.
- Intl `'ko-KR'` comparison → `'en-US'` (or the locale the en path uses — read the code).
- Category (c) plain data (message bodies, agent/tab names, labels passed as props, long texts) → English, except deliberate cases: the `hangul-ok` Markdown heading test, `StructuredTextView` near-marker passthrough data, and the legacy wire marker in `wsFrame.ts`.
- Category (b) i18n machinery (`src/i18n/*.test.ts`, the language blocks of other files): keep Korean where Korean is the point; `index.node.test.ts` asserts English after setup; cases that only used Korean because it was the default become English.
- `src/lab/terminal/fixtures.ts`: unchanged (deliberate double-width sample).
- Shell Rust: in `src-tauri/src/layout/tab_name.rs` the tests listed as "Korean where English would do" (built on the `korean()` helper without testing Korean: `an_auto_tab_is_named_after_its_focused_slot`, `a_named_tab_keeps_its_name…`, `an_agent_missing_from_the_ledger…`, `a_slot_holding_unknown_content…`, `placing_content_in_a_new_tabs_only_slot…`, `new_tabs_are_auto_named_everywhere`, `agent_slot_with_blank_ledger_name_is_agent_word`) and `title_with_tab_and_number` → English, dropping their `hangul-ok` marks. Tests of the Korean table, old Korean saved files (`state/convert.rs`), and multi-byte fixtures stay.

## 3. Units

- **U1** frontend: setup + all frontend test files (one coder; files overlap through the shared setup).
- **U2** shell Rust tests (`tab_name.rs` and `title_with_tab_and_number`'s file) — small; same coder after U1.

## 4. Test plan

- Full `npm test`; compare test names before/after (no loss).
- `cargo test` for the shell crate's touched modules (qa binding row).
- `node scripts/check-hangul.mjs`; Hangul line count in tests before/after.
- Mutation sample (qa): change two en strings used by converted assertions (one positive, one negative/regex) and confirm failures.

## 5. Decisions (main)

- D1 Plain Korean test data becomes English too (no reason to keep it; fewer exemptions).
- D2 Keep Korean only where Korean is the subject of the test.

## 6. Review record

- (pending)
