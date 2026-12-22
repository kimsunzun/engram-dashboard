# ADR-0535: A shown shortcut key is one that would act on that very place

- Status: Accepted (2026-12-22, basis: S68 TRD §8 as refined in the U9 code review; main's decision under ADR-0505 decision 7 and PRD R12)
- Related: ADR-0505 (decision 7: bound keys are shown next to their commands) · ADR-0526 (areas and the chain) · ADR-0528 (list, set and reset) · `docs/process/S68-keybindings/trd.md` §8, B12 · `docs/tracking.md` T-227 (rows that spell their target differently), T-228 (menu placement in very small windows)

## Context
ADR-0505 decision 7 says bound keys are shown next to their commands in right-click menus and tooltips. A key bound to a command does not act the same everywhere: a deeper area can take it, a row's `args` can name another tab or slot, and a target such as `agentId` is filled only from a chat or terminal area. The first version matched keys to commands by the command id and the slot's outer element, and the U9 review found labels that promised something the key did not do there: a `tab.close` key on every tab's close button though it closes the active tab, a slot key inside a terminal whose own row takes that key, and Kill Agent's key on a slot where the key run has no agent.

## Decision
1. **A menu item or tooltip shows a key only if pressing it at that place would run that command on that place's own target.** Otherwise it shows none.
2. **The place is the one the user would press the key in.** For the slot menu it is the innermost keyboard area of the slot's content (a terminal's `.xterm`, the graph canvas, a chat root), else the content root, else the slot frame; for the tab bar's tooltips it is `tabbar`, then `global`.
3. **Targets are worked out the way the key run fills them**: the row's `args`, then the place's chain (`chainTargetArgs`), then the command's own fallback that the chain cannot know (the active tab for `tab.close`). A key whose required target would stay empty is not shown.
4. **The order is the resolver's**: deepest area first, the latest user row first, and among default rows the first declared. `when` is ignored, because it depends on the moment.
5. **Labels are read live** from the keymap rows. Text is `Ctrl+Shift+Y`, not translated: right-aligned in menus, `Title (Ctrl+T)` in tooltips.

## Rejected alternatives
- Show any key bound to the command, wherever it is bound — dropped: the review reproduced labels for keys that act on another tab or fail (grounds: review, code).
- Give the label code its own table of which target each command defaults to — dropped: the first such table disagreed with the resolver for `agentId`; deriving it from the resolver's own fill closed all the cases at once (grounds: review, code).
- Hide the key of every row that names a target in `args` — not taken: it would also hide keys that do act on this very tab or slot. It stays an option of T-227 (grounds: code).

## Rationale
A label is a promise. A missing label costs a look at `keybindings.list`; a wrong one makes the user close or stop the wrong thing. VS Code shows the key next to every appearance of a command; this app adds the place, because here one command appears once per tab and per slot.

## Consequences / invariants
- A new place that shows keys passes its element and its own target to `src/keymap/labels.ts` and does not match rows itself.
- When the resolver starts filling a new target argument, the labels follow through `chainTargetArgs`; a second rule for it must not appear.
- Target spellings are compared exactly, so a row that names the same tab, slot or window in another spelling shows no key (T-227, pending the user).
- The elements whose markers the slot menu's place reads carry a comment naming `SlotContextMenu.tsx`.
