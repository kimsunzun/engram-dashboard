# S100 — the round after the user looked at the result page (2026-12-30)

**Status: done 2026-12-31** (points 1 – 7; what is left of it = T-390 (9) – (12)). One bundle, one round: code → review → QA with the app → result page → merge. Decided with the user item by item; nothing here is open but where it says so.

## What the user decided

- Edit… of a listed PC works while "Connect with other PCs" is off (convention: products that keep the list keep both; `docs/research/remembered-entry-while-feature-off-2026-12-30.md`). Coded: 59038ff3e.
- A text whose words change by themselves never moves the page; an entry that comes or goes may; what the person did (window size, opening a detail, the outcome of a press) may. No layout is changed to keep this rule. 「내가 얘기한건 텍스트가 길어지면 그냥 밑으로 내려야지 레이아웃을 왜 변경하냐고」 · 「뭔가 항목이 추가되면 스크롤이 변경되는건 맞지」 (ADR-0592).
- That rule holds for the whole app, after Google's guidance (web.dev, Optimize CLS: reserve the space); chat and terminal are left out, since they grow by nature. Not a sweep through old screens: from the next new or changed screen on. 「그거 기준으로 앱 전체 적용하면 될듯. 구글 룰 잘 따르면 될것같아. 모르는거 있으면 물어보고.」
- Left as they are: the check of the list file and its dialog, the Windows dialog, "Starting…" right after the name (places in a tree row = T-393, later with the user), [Add PC] grey while off.

## To do

1. Against 467caa487 (compare with its parent 4da95a8a3): PCs and phones that ask go back to the lists on the page, as at 4da95a8a3 (sections with [Ignore] and [Add] per row, only while there are any, at their former place). The always-there row with counts, [Review…] and its dialog go, with texts, styles, tests, fixtures and harness shots. Keep what holds for the list too: a row without a name has the ID end once, as its title; with the switch off a PC that asks can be ignored but not added and one line says why, a phone can be added; all of it off while the page is blocked; the focus hand-over when a row leaves (ui-rules R44).
2. PCs nearby: a plain list that grows; the empty, off and blocked text as one row.
3. Texts stay as built (relay hint in the Relay server row, second line of the switch rows, lines under the groups, ID and Name rows, block line). The state line of a listed PC: its texts are the page's own, so they stand in one cell (`OneCellText`) and WRAP instead of being cut. The daemon's warning after it, of unknown length, keeps one line with an ellipsis, whole in the Edit dialog. If the cell makes every row two lines tall at 970 px for a text that hardly ever shows, show the user a picture and ask.
4. Rules: ui-rules.md R56 becomes the rule for the whole app in the user's words above, and R31, R55, R57 where they cite the row, the box or the dialog; settings-ui-conventions.md rules 5 and 9; ADR-0592 gets the app-wide scope and the web.dev source (open the page again first); comments (PcConnectionTab.tsx head, knocks.tsx); rows in docs/unverified-tests.md on the asking row and its dialog.
5. `capture-harness` `heights`: text states are compared with the same entries only.
6. Known from the last review, cheap to take along (T-390): a row under PCs nearby that leaves while it has the focus scrolls the page to [Add PC] (`focus({ preventScroll: true })`); an old duplicate-identity warning still colours a PC while every method is off (`notLinking(state)` instead of the two flags in otherPcs.tsx).
7. Result page `test-result.html`: items 2 and 8 anew (2: Edit… works while off, and a picture with two methods stored as on, since the present one shows all off and misled the user), then `result-list.mjs add` (the user's answers to changed items go, that is meant).

## State of the code

Points 1 – 3 were begun by a worker that was stopped in the middle; its work is the commit "[unfinished, not tested]" on v0.5.0/fix/pc-connection-feedback. tsc passed, no test was run, no picture looked at: read it as a draft, or take it back and start from 855f9bbc6.
