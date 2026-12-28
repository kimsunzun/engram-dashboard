# ADR-0566: Every popup closes through one hook, layer numbers live in one table and a box opened in a dialog belongs to that dialog

- Status: Accepted (2026-12-28, basis: user agreement 2026-12-28 to share the popup behaviour and put Esc into the shortcut system 「아니 구현하고 이것까지 포함해서 하면될듯. esc? 이건 단축키 시스템? 에 편입시키면 되려나?」; the rules of decisions 2 to 5 are Claude's, confirmed by the S90 code review)
- Related: Amends ADR-0530 (decision 1 a dialog over a popup does not close it) · Amends ADR-0539 (decision 3 where the hook lives and decision 4 who answers Esc) · Amends ADR-0533 (where the menus get their registration) · Amends ADR-0429 (a popup opened inside a dialog) · Amends ADR-0498 (clampMenuPosition and the usage popup) · ADR-0237 (Esc in the chat) · ADR-0484, ADR-0547 (the shared modal and its input gate) · ADR-0535 (key labels) · `docs/conventions/ui-rules.md` R18, R19, R23, R30 · `docs/process/S90-shell-refactor/README.md` · tracking T-286 (1), T-340 (2)

## Context
S79 gave every popup one frame, but only menus had the whole closing behaviour (`useMenuFocus`). Five other popups each wrote a part of it, so Esc did nothing once the focus had left the box (T-286 (1)), the focus was lost after some closings, and each popup chose its own z-index: popovers at 1000 were painted over a dialog at 50. A box opened from inside a dialog was a child of the body, which the modal stack marks `inert`: in the phone's refused-start dialog [Relink] and the row menu could not be used.

## Decision
1. **One hook closes every popup:** `src/components/ui/usePopup.ts`. A menu has it through `ContextMenu`, every other popup through `PopupSurface`, whose `closing` is required: the popup's options, or `own` for a box that is no popup (a tooltip, the preset detail card). It holds the press outside, the focus leaving, the registration of ADR-0530, Esc, the hidden tab, a phone's Back and where the focus goes.
2. **Esc stays the keymap's** (`popup.close`, ADR-0530). The popup answers it itself only where no keymap runs: in the launch-block window, and under a dialog, which pauses the keymap. One Esc closes one layer: the popup first, then the dialog. An Esc the user unbound leaves the popup open.
3. **A dialog over a popup does not close it.** While a dialog that the popup is not inside covers it, focus and presses there are not "outside"; afterwards the popup has the focus again and what was typed is kept. Menus still close under a dialog.
4. **A box opened from inside a dialog renders in that dialog's overlay**, beside its box, not in the body. So it is not inert, is above the dialog, and its presses and keys are not the dialog's.
5. **Layer numbers stand in one table**, `src/components/ui/layers.ts` (detail card, tooltip, popup, menu, modal). `FloatingLayer` and `Modal` set them; a caller gives none.
6. The usage popup is placed by `FloatingLayer` and closes with its tab; `clampMenuPosition` is gone.

## Rejected alternatives
- **A second hook beside `useMenuFocus` for popups with a search field** (built in parallel for T-286, aae7b9d7d) — two copies of the registration and of the focus rule. Grounds: code.
- **Follow ADR-0530 decision 1 to the letter and close a search popover when a dialog comes up** — an approval question that appears by itself would throw away what the person was typing. Grounds: code review; before this change the popover survived.
- **A higher number for boxes inside a dialog** — visible again, but still inert. Grounds: code (`modalStack.ts`).
- **Every dialog leaves its popups to a `paused` option of the caller** — a caller can forget it; the modal stack already knows. Grounds: code.

## Rationale
- Closing on Esc, on a press outside and when the focus leaves is the behaviour ADR-0530 and ADR-0533 took from HTML close watchers, Radix and VS Code; this record only gives every popup the same implementation.
- Tests in jsdom do not see painting or `inert`: the refused-start dialog has to be looked at on a phone or emulator.

## Consequences / invariants
- A new popup goes through `PopupSurface` (or `ContextMenu`) and gets a row in `src/components/ui/popups.test.tsx`; a scan there fails for one that has none.
- No z-index for a floating box outside `layers.ts`.
- The overlay of `Modal` has no transform, filter or overflow: a fixed box inside it would be shifted or cut.
- A focus request that arrives late (an answer, a row that mounts later) looks where the focus is now (`src/components/preset/lateFocus.ts`), or it closes the popup the person opened meanwhile.
