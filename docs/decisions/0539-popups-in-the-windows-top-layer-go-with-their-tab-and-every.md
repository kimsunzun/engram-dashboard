# ADR-0539: Popups in the window's top layer go with their tab, and every shared menu has the slot menu's popup behaviour

- Status: Accepted (2026-12-23, basis: review of the S68 × master merge) · partly replaced by ADR-0566 (decision 3 where the hook lives and decision 4 who answers Esc)
- Related: Amends ADR-0533 (the menu on a hidden tab, and where useMenuFocus lives) · ADR-0493, ADR-0498 (`FloatingLayer`, `ContextMenu`) · ADR-0530 (open popups and Esc) · ADR-0535 (key labels) · ADR-0056 (hidden tabs stay mounted) · `docs/reference/architecture.md` (frontend rules) · `docs/tracking.md` T-286 · Amended by ADR-0566 (decision 3 where the hook lives and decision 4 who answers Esc)

## Context
ADR-0533 registered two menus, the slot menu and the agent-tree row menu, and left a menu on a hidden tab mounted: both were inside their slot's DOM, so they vanished with the tab, and no shared signal said that a tab was hidden. S25 then moved every menu into one component drawn in the window's top layer (`src/components/ui/ContextMenu.tsx`), outside the tab's DOM. With the keymap taking Ctrl+Tab before the menu sees it, a menu or search popover stayed on screen over the next tab with the focus, and Enter acted on a row no longer shown.

## Decision
1. **A top-layer box goes with its tab.** `WindowLayout` provides whether each tab is shown (`src/components/ui/tabShown.ts`); `FloatingLayer` does not draw a box whose tab is hidden, and calls `onTabHidden`. Whatever switched the tab — a default key, a user's key, a click, the LLM — has the same effect.
2. **Menus and search popovers close then** (`onTabHidden`) and stay closed when the tab comes back. Nothing gives the focus back into the hidden tab. A box that is not a popup of the moment (the preset detail card, a tooltip) is only not drawn, and returns with its tab; a press in the other tab does not close it. A press outside the card in its own tab still does, and a press on another tab's head is one (S25 PRD E1).
3. **`useMenuFocus` lives in `ContextMenu.tsx`**, so registration, closing when focus leaves, focus return and key labels hold for every menu built on it.
4. **A menu's own Esc handling runs only in a window with no keymap** (`isKeymapInstalled`; today the launch-block window). Elsewhere Esc is the `popup` row, and unbinding it leaves the menu open.

## Rejected alternatives
- **An unbind row for Ctrl+Tab in area `popup`** — restores the old result for one default key only; a user's key, a click on another path and an LLM `tab.switch` would still leave the popup behind. Grounds: review.
- **Each popup watches the shown tab itself** — eight copies of one rule. Grounds: code.

## Rationale
- ADR-0533 did not close overlays on a hidden tab for lack of a shared signal. React context passes through a portal, so one value at the tab canvas reaches every box opened from it.

## Consequences / invariants
- ADR-0533's last consequence ("a menu on a hidden tab stays mounted until closed") no longer holds.
- A new top-layer popup is drawn through `FloatingLayer`; one that must close with its tab passes `onTabHidden`; one that stays detaches its outside-press listener while its tab is hidden.
- The slot right-click menu, which used to reappear when its tab came back, stays closed.
