# ADR-0531: The agent monitoring picker renders through the shared Modal, keeps its own keys under the keymap pause and drops the overlay marker

- Status: Accepted (2026-12-20, basis: `docs/reference/architecture.md` modal rule (ADR-0484), recorded as S68 TRD §12 A5 and C27 at c5889b39; focus after a selection pending the user) · partly replaced by ADR-0537 (onBackdrop = close) · partly replaced by ADR-0577 (decision 5, focus after a selection)
- Related: ADR-0484 (every modal renders through `Modal`) · ADR-0067 (the picker as the search popup of path 1) · ADR-0237 (overlay marker read by the chat interrupt) · ADR-0505 (keymap pause under a modal) · ADR-0530 (non-modal popups) · `docs/process/S68-keybindings/trd.md` §9, §12 A5, C27 · `docs/research/popup-escape-conventions-2026-12-20.md` · Amends ADR-0237 (data-engram-overlay on the AgentMonitoringPicker backdrop) · Amends ADR-0067 (search popup) · Amended by ADR-0537 (onBackdrop = close) · Amended by ADR-0577 (decision 5, focus after a selection)

## Context
The agent monitoring picker (`AgentMonitoringPicker`) has a backdrop of its own and a document Esc listener, with no Tab trap. That makes it a modal that predates the rule "Modals render through `src/components/ui/Modal.tsx` (portal, modal stack, backdrop, Tab trap, shortcut pause) — no modal of its own" (ADR-0484). In TRD v5 its keys were `popup` rows reached by a redirect, which review kept finding defects in (ADR-0530). Main settled the picker by that rule, under the user's criterion 「관례를 좀 제발 봐봐 이런건 단축키 우리가 창의적으로 새로 창조하는거야? 관례가 있는데」.

## Decision
1. **The picker renders through `Modal`**: `onEscape` = close, `onBackdrop` = close, `initialFocus` = its search input, `labelledBy` on an id its label gains, and `testId`. Its own backdrop, document Esc listener and focus effect go. The box is centered like every modal's.
2. **Its keys stay its own, like every modal's.** `Modal` pauses the keymap, traps Tab and makes the rest of the window inert, so the picker's input keeps its arrow and Enter handler as it is (any modifier) — not keymap rows, not rebindable. `popup > textInput` and `popup.next` / `popup.previous` / `popup.choose` go, since only the picker used them.
3. **It drops `data-engram-overlay`.** The marker served only the chat-interrupt guard (ADR-0237), and under the `Modal` no key reaches the chat; kept, it would also make the picker a `popup` area.
4. **Focus return on cancel (Esc or backdrop).** `monitoringPickerStore.open` records `document.activeElement` only on the picker's closed→open transition (kept across a replacement open), on every path (slot menu, key, LLM). After the `Modal` has unmounted, in a passive effect of the picker host (the `PcDialogHost` pattern), focus goes to that element if it is connected, is not the body and has no `[inert]` ancestor, with a check that focus took; else to a `[tabindex="-1"]` descendant of the target slot's frame; else it stays on the body.
5. **Focus after a selection is pending the user, not decided.** Provisional default: focus is not moved and stays on the body, as today; slot commands still find a target through the focused-slot fallback. The open option is a one-shot pending focus for the new content (the APG "logical work flow" case).

## Rejected alternatives
- **Keep the picker's own backdrop and document Esc listener** — violates the modal rule of `docs/reference/architecture.md` and ADR-0484 (no modal of its own), and leaves it without the Tab trap, inert background and shortcut pause that `Modal` gives every modal. Grounds: code, review.

## Rationale
- `Modal` already gives the Tab trap, the modal stack's inert background and `pauseKeybindings`; callers keep their own key handling, backdrop action and initial focus, and focus return stays with the host (ADR-0484 decision 1).
- WAI-ARIA APG dialog-modal: "When a dialog closes, focus returns to the element that invoked the dialog unless … The invoking element no longer exists. Then, focus is set on another element that provides logical work flow" (fetched 2026-12-20).
- `PcDialogHost` records the opener only when no request was shown before and returns focus after unmount with the same checks.

## Consequences / invariants
- The keymap never sees the picker's keys; a user cannot bind them, and they are not listed by `keybindings.list`.
- The store records the opener only on closed→open; recording on a replacement open would record the picker's own search field.
- Focus return runs only after the `Modal` has unmounted (the app root stays inert until the modal stack's cleanup).
- Intended behaviour changes: the box is centered (today 12vh from the top), Tab stays inside it, the rest of the window is inert and shortcuts are paused while it is open.
- Pending (결정 대기): where focus goes after a selection (TRD C27 options).
