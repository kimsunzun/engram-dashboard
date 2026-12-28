# S91 — screen bugs from the tracking list

- In scope (user 2026-12-28 「할거 있으면 해」, 「쭉쭉 해. 뭔가 결정이 필요없는건 너가하고 결정이 있는건 외부 사례 조사한다음에 올리면 될듯?」): the bugs with one obvious fix. A part that needs a choice is researched and goes to the user.
  1. T-348 — a terminal shows old lines overwritten after a resize
  2. Agent tree: T-344 (menu of another row, focus after a delete) · T-315 (the "may still finish" line stays) · T-277 (a rename loses or takes the focus)
  3. T-316 — a refused close of a tab is not shown
  4. Chat: T-339 (wide tables and formulas are cut) · T-340 (1) and (5)
  5. T-340 (9) — the library list names a problem by its code (T-286 (1) went to the popup work of S90)
  6. T-338 (1) — a rename question shows an old name
- Not in scope: the phone's screens (T-351, T-352, T-354; one rework of their own) · T-193 (cause not known, needs the live app).

## Result (2026-12-28)

QA at 1a569e57a, debug and release builds, a real console, 120 printed lines compared one by one: rows grown 0 lost, a view in a larger slot 0 lost (101 to 104 before), one size per attach. The agent tree, the tab close, the chat and T-341, T-342 of S89 pass in the app. T-338 (1) is not built yet. Left open: T-358 to T-361.

## Documents

- `trd-resize.md` — T-348: Implemented (ADR-0564). The rest are bug fixes without a TRD.
- `docs/research/open-ui-choices-other-products-2026-12-28.md` — what other products do about ten open choices.
