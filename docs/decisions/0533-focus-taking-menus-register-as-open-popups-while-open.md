# ADR-0533: Focus-taking menus register as open popups while open

- Status: Accepted (2026-12-21, basis: S68 U8 code review — the case TRD §13 "A menu without focus" said to watch for was found reachable; that section prescribes this remedy) · partly replaced by ADR-0539 (the menu on a hidden tab, and where useMenuFocus lives) · partly replaced by ADR-0566 (where the menus get their registration)
- Related: Amends ADR-0530 (decision 4 menus do not register) · ADR-0505 (one keymap) · ADR-0526 (area `popup`) · ADR-0531 (picker through the shared Modal) · `docs/process/S68-keybindings/trd.md` §4-5, §13, C26, C28 · `docs/reference/architecture.md` (non-modal popups) · `docs/tracking.md` T-277 · Amended by ADR-0539 (the menu on a hidden tab, and where useMenuFocus lives) · Amended by ADR-0566 (where the menus get their registration)

## Context
ADR-0530 decision 4 kept the slot right-click menu and the agent-tree row menu out of the open-popup registry: they take focus on open and close when it leaves, so their own `popup` row closes them on Esc. TRD §13 named the gap — if the focused element inside a menu leaves the DOM, focus can fall to the body without a `focusin`, the menu stays open and Esc cannot reach it — and prescribed registering such a menu like the usage popup, under C26's conditions, if review found a real case. The S68 U8 reviews found two: the slot menu when its focused "New content" row disappears because the slot's content changes underneath it, and the tree row menu when Ctrl+Tab hides its tab (display:none can drop focus to the body).

## Decision
Both menus register their element and close handler in the open-popup registry while open (`useMenuFocus` in `src/components/slot/SlotContextMenu.tsx`): only after focus has landed on the menu, and they unregister when dismissal starts and on unmount. They meet C26's conditions: they open with focus on themselves, close as soon as focus moves outside them, and hold no terminal or text input. Their own `popup` row still closes them while focus is inside; the `global` Esc row closes the topmost registered one while focus is on the body.

## Rejected alternatives
- Keep the menus unregistered and accept that Esc cannot close a menu whose focus fell to the body — dropped: review traced reachable paths for both menus, and before S68 the row menu closed on any Esc (grounds: review).
- Put focus back on the menu when it loses focus to nothing (a `focusout` with no related target) — dropped: it cannot tell an element removed from under focus from the window losing focus, and it adds a timing rule where the registry already exists (grounds: review; weak).
- Close every overlay when its tab is hidden — not taken now: the frontend has no shared tab-hidden signal (TerminalSlot runs its own IntersectionObserver, ADR-0056), so each overlay would need new state; the cross-family reviewer re-issued the finding as for reference once registration lets Esc on the body close them (grounds: code, review).

## Rationale
TRD §13 fixed this remedy in advance for exactly this finding. The registry, the `global` Esc row and its `when` already exist for the usage popup (ADR-0530), so the menus reuse them with no new mechanism. Deeper Esc rows (chat interrupt, rename cancel, the menus' own `popup` row) still win first, and the default `global` Esc row has no other action, so an Esc on the body that closes a menu takes nothing away.

## Consequences / invariants
- A menu registered here must keep C26's conditions; if a menu ever holds a text input or can be open with focus outside it and its owner, it must stop registering or meet them again (a registered popup must never see a terminal key target — AC5).
- Every close path ends in the same cleanup, which unregisters; the dismissal path unregisters first.
- A menu on a hidden tab stays mounted until closed; Esc on another tab's body can close it (topmost first). Clicking the tab head to return closes it by an outside mousedown.
