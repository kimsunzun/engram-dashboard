# S79 whole-task review, open findings (2026-12-27, verdict FIX, reviewed 25dd928d7)

One lead-family reviewer (no cross-family check). None of these is fixed yet. Remove this file when they are closed.

1. **must** Agent row menu drops the red item and the separators: "Delete" and "Stop" are plain (`AgentList.tsx` local `RowMenuItem` type and its mapping). Build `ContextMenuItem[]` directly, as the library tree does (R34, picture).
2. A leave does not wait for sends in the General and Agents tabs (`NewAgentPresetPicker`, `GeneralTab`, `AgentsTab` reset): register the wait scope once per panel in `SettingsSlot`.
3. A second press on a menu button closes and reopens the menu: `GeneralTab` language, `TagChip`, library filter, library tree "more" (the last two also lack `aria-expanded`). Share RowMenu's guard.
4. `agentlist.createAgent` from a key with a wrong `outputFormat` fails silently: coerce inside `createAndStart`'s try.
5. "Details" in the approval popup looks pressable during the first second: pass the held state from `RequestBody`.
6. `rawControls.test.ts` does not count `SoftDisabledButton` used by screens: AddItemsPopover, AgentTargetEditor, NewAgentPresetPicker, ProblemList, ListTable, SectionHead, UnsavedDrafts.
7. ADR-0548 says rules 2 - 5 and 7 of settings-ui-conventions.md no longer hold; they were rewritten to state ADR-0548. Replace that bullet.
8. Batched: several disclosure heads, copy helpers, spinners and DIMMED styles; "More actions for" quoted differently (en.ts:490, :802).
9. Batched: six unused colour names in src/index.css:19-27; two keys on one line (en.ts:802, ko.ts:726); README still "being built"; the launch-blocked window departs from the picture without a note.
