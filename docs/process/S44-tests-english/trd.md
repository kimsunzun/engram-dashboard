# S44 TRD — frontend tests assert English

- **Status:** Implemented · edition 3 · 2026-11-30 · canonical ADRs: ADR-0372 · ADR-0373 · ADR-0383 (decisions 5 and 6 amended by this topic — new ADR before coding).
- PRD: `prd.md`. Reference files changed: `docs/reference/structure/i18n.md` (it states the tests run in Korean).

## 1. Facts (scout 2026-11-30, master b5a057d7)

- Baseline `npx vitest run`: 130 files · 2884 tests green.
- 34 frontend test files + `src/lab/terminal/fixtures.ts` hold Hangul (full Hangul range, as `check-hangul.mjs` counts). No hard-coded Korean in components — every Korean expected UI string is a `ko.ts` value or an interpolation of one; the key → en mapping is mechanical (some Korean words map to several keys: pick by the component's key).
- 16 test files call `setLanguage` (incl. `intlLocale.test.ts`, `react.test.ts`, `languageSetting.test.ts`, which hold no Hangul); they switch ko→en and restore `setLanguage('ko')` in `afterEach`/`finally`; `index.node.test.ts` asserts the setup made Korean; `index.test.ts` "UI language" cases assume `ko` is current.
- Vacuous-pass risks: weekday guards `/[일월화수목금토]/`, `/로그아웃|API 키|한도가 없는/`, `/리셋|뒤|↻/`, `/분 전|방금/`, `not.toContain('리셋' | '뒤' | '갱신 중' | '되돌릴 수 없')`, many `queryByText('<ko>')).toBeNull()` (ViewLayoutRenderer, AgentList, usageFormat, UsageSlot, RestoreModal).
- `usageFormat.test.ts` compares with a hard-coded `'ko-KR'` Intl formatter.
- Shell: default `Lang::En`; every Korean-asserting Rust test sets Korean explicitly.
- `check-hangul.mjs` exempts non-comment, non-title text in `src/**/*.test.ts(x)`; elsewhere `hangul-ok` marks.
- ADR-0383 decision 6 pins frontend tests to `ko`; decision 5 is the test exemption. `vitest.config.ts` comments say tests start in Korean.
- Today a component that hard-codes English text instead of calling `t()` fails its Korean assertion; there is no lint rule for JSX literals.
- The legacy wire marker (`wsFrame.ts`) equals the Korean `chat.droppedOutput`, so `queryByText(marker)` is null only in English.
- At boot `<html lang>` is empty and the language is already `en`; `setLanguage('en')` in setup is a no-op.

## 2. Design

- `vitest.setup.ts` → `setLanguage('en')` plus `document.documentElement.lang = 'en'` when a document exists (the call alone is a no-op at boot); comments in it, in `vitest.config.ts`, in `index.test.ts` ("The setup file starts every test file in Korean" and its `afterEach` setting `lang = 'ko'`) and the `ko.ts`-circularity comment in `slotContentCommands.test.ts` rewritten. Restores in tests go back to `'en'`; switch tests start from English and switch to Korean where they used to switch to English (the switch is still tested both ways where it was).
- Category (a) UI text: replace with the `en.ts` value of the same key (or the same interpolation in English). Substring checks (`StateFileNotice`) pick an English substring of the same message part.
- Negative and regex checks: build them from the `en.ts` value of the same key (escaped, same case — e.g. `usage.ageJustNow` is 'Just now'), not hand-picked words. Where English has no equivalent token (the Korean weekday guard `/[일월화수목금토]/`, `'뒤'`), replace with the English output the code could wrongly emit (English weekday names) or drop the check when a positive exact-value assertion already covers it — say which in the commit body. Each kept check must be able to fail.
- No-change / no-call checks (a listener not called, a dismissed band staying dismissed across a switch, a draft not saved by a switch, a setting value not applied, i18next options with `lng`, a direct `changeLanguage`): the language the test applies must differ from the one it starts in — after the flip these tests switch to `ko` (or start from `ko`). Coder check: temporarily log every no-op `setLanguage` call with `expect.getState().currentTestName` and the call site (skipping the setup call and `afterEach`/`finally` restores), run the suite, review the list against this rule, remove the instrumentation; direct `i18n.changeLanguage` calls are reviewed by reading.
- StructuredTextView legacy marker: the `queryByText(marker)` absence assertion stays in the English phase; in the Korean phase the marker text is the correct output.
- Intl: only `usageFormat.test.ts` line ~156 (`'ko-KR'` formatter compared with `formatClock` under the default) → `'en-US'`; the block that sets Korean explicitly keeps `['ko-KR','en-US']`.
- Category (c) plain data (message bodies, agent/tab names, labels passed as props, long texts) → English, except deliberate cases: the `hangul-ok` Markdown heading test, `StructuredTextView` near-marker passthrough data, and the legacy wire marker in `wsFrame.ts`.
- Category (b) i18n machinery (`src/i18n/*.test.ts`, the language blocks of other files): keep Korean where Korean is the point; `index.node.test.ts` asserts English after setup; cases that only used Korean because it was the default become English.
- `src/lab/terminal/fixtures.ts`: unchanged (deliberate double-width sample).
- Guard replacing the lost hard-coded-text check: one new test file renders, in Korean, with its own fixtures that use no table words, these surfaces and states: App (default) · ViewLayoutRenderer (empty and agent slots) · AgentList (rows, open row menu, empty list) · UsageSlot (summary and open popup) · ConnectionNotice (each band kind) · slot context menu (open) · RestoreModal · StateFileNotice · TitleRow. It fails when the trimmed text of a text node, `aria-label`, `title` or `placeholder` equals an `en.ts` value without placeholders that differs from its `ko.ts` value, or contains a static piece (≥ 3 characters, split around `{…}`) of such a value with placeholders; values identical in both tables are skipped; fixtures carry no raw English error causes (ADR-0383 decision 2 keeps those English inside Korean text). Coverage is limited to those surfaces and states (D3).
- `check-hangul.mjs`: remove the frontend-test exemption — test files then need `hangul-ok` like other code (the kept Korean gets the marker); update `src/util/checkHangul.test.ts`; delete the then-dead `testTitleSpans` / `isFrontTest` / `titleMask` code and the 「Accepted residual」 header note. Korean kept inside multi-line template literals uses `hangul-ok-begin` / `hangul-ok-end` blocks.
- Shell Rust: in `src-tauri/src/layout/tab_name.rs` the tests listed as "Korean where English would do" (built on the `korean()` helper without testing Korean: `an_auto_tab_is_named_after_its_focused_slot`, `a_named_tab_keeps_its_name…`, `an_agent_missing_from_the_ledger…`, `a_slot_holding_unknown_content…`, `placing_content_in_a_new_tabs_only_slot…`, `new_tabs_are_auto_named_everywhere`, `agent_slot_with_blank_ledger_name_is_agent_word`) and `title_with_tab_and_number` (same file) → English, dropping their `hangul-ok` marks; delete the `korean()` helper if it has no caller left. Tests of the Korean table, old Korean saved files (`state/convert.rs`), and multi-byte fixtures stay.

- ADR: a new ADR amends ADR-0383 decisions 5 and 6 (tests default to English; Korean test text needs `hangul-ok`; the Korean-render guard) — written with `/engram-adr` before coding. `docs/reference/structure/i18n.md` updated in the U1 commit.

## 3. Units

- **U1** frontend: setup + all frontend test files + the guard test + `check-hangul.mjs` exemption + `i18n.md` (one coder; files overlap through the shared setup).
- **U2** shell Rust tests (`tab_name.rs`) — small; same coder after U1.

## 4. Test plan

- Full `npm test`; compare test names before/after — no loss; every added or renamed test (the guard file, changed `checkHangul.test.ts` cases) listed.
- `cargo test` for the shell crate's touched modules (qa binding row).
- `node scripts/check-hangul.mjs`; Hangul line count in tests before/after.
- Mutation sample (qa): change two `en.ts` values used by converted assertions (one positive, one negative/regex) and confirm the converted assertion itself fails (not an earlier exact check); hard-code one string in a component and confirm the guard test fails.

## 5. Decisions (main)

- D1 Plain Korean test data becomes English too (no reason to keep it; fewer exemptions).
- D2 Keep Korean only where Korean is the subject of the test.
- D3 The hard-coded-text check moves from "every test in Korean" to one Korean-render guard test.
- D4 Frontend tests lose the Hangul-check exemption once converted.

## 6. Review record

- 2026-11-30 · PRD+TRD · light (user 2026-11-30: no codex for documents; round 1 also had one codex pass) · PASS at edition 3 (7ba6be11) — the one remaining recommendation (guard matching: equality for plain values) applied in this edition's final text.
