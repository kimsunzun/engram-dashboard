// The one focus return of what closes: menus and popups (`usePopup.ts`), dialogs (`useDialogReturn.ts`), the agent monitoring picker.

import { mayTakeFocus } from './modalStack'

/** Marks the root that `LayoutLeaf` gives every slot, for a slot whose content has nothing that takes the focus; its value is the kind of content. */
export const SLOT_ROOT_ATTR = 'data-slot-root'

/** The root of what the slot in `frame` shows, if that has one — not the slot's own (`SLOT_ROOT_ATTR`). */
export function contentRoot(frame: Element): HTMLElement | null {
  return frame.querySelector(`[tabindex="-1"]:not([${SLOT_ROOT_ATTR}])`)
}

/** Nothing has the focus: neither a press nor an action put it anywhere. */
export const focusOnBody = () => document.activeElement === null || document.activeElement === document.body

/** Focuses `el` when it may take it (`mayTakeFocus`); `true` = it did take it (a disabled or hidden element refuses). */
function takesFocus(el: Element | null | undefined): boolean {
  if (!mayTakeFocus(el)) return false
  el.focus()
  return document.activeElement === el
}

/**
 * ADR-0531: focus back to `opener` when it can take it; otherwise to what `fallback` names, if given; otherwise to a
 * `[tabindex="-1"]` descendant of `frame` (a rich slot's root), if any; otherwise focus is left where it is — the slot's own root
 * (`SLOT_ROOT_ATTR`) would take it with no key of its own and the ring elsewhere.
 */
export function returnFocus(opener: Element | null, frame: Element | null, fallback?: () => HTMLElement | null): void {
  if (takesFocus(opener) || takesFocus(fallback?.())) return
  if (frame !== null) contentRoot(frame)?.focus()
}
