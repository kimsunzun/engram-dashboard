// Gives the DOM focus to what a slot shows: after a tab or a slot changed, for F6 and for an agent a person chose (`ShownTabFocus.ts`), and for a
//   press in a terminal's slot beside the terminal (`LayoutLeaf.tsx`).

import { isPhone } from '../../device/phone'
import { coarsePointer } from '../../device/pointer'
import { isTypingTarget } from '../../keymap/areas'
import { mayTakeFocus } from '../ui/modalStack'
import { contentRoot } from '../ui/returnFocus'

/** Not under a `display: none` — the browser drops the focus of an element that gets one only at the next frame. */
export function drawn(el: Element): boolean {
  for (let at: Element | null = el; at !== null; at = at.parentElement) if (getComputedStyle(at).display === 'none') return false
  return true
}

/** Focuses `el` if it may have the focus here; `true` = it has it. ★A finger gets no focus in a terminal or a text field★: that opens the on-screen keyboard. */
export function giveFocus(el: Element | null | undefined): boolean {
  if (!mayTakeFocus(el) || !drawn(el)) return false
  if ((isPhone() || coarsePointer()) && isTypingTarget(el)) return false
  el.focus({ preventScroll: true })
  return document.activeElement === el
}

/** What takes the keys of the terminal in `frame`; `null` = no terminal is drawn there. */
export function terminalInput(frame: Element): Element | null {
  return frame.querySelector('.xterm textarea')
}

/** What takes the typing in `frame`: the terminal's input, the chat's box, the agent tree (its rows are never the input); `null` = nothing there does. */
export function slotInput(frame: Element): Element | null {
  return terminalInput(frame) ?? frame.querySelector('[data-rich-live] textarea, [data-agent-list] [role="tree"]')
}

/** Gives the focus to what the slot in `frame` shows: its input, else its root; `false` = it shows neither yet. */
export function focusContent(frame: Element): boolean {
  return giveFocus(slotInput(frame)) || giveFocus(contentRoot(frame))
}

/** The panel of a failed start (`RuntimeFailurePanel`): it goes when the agent runs, so the focus on its button has no future. */
export const FAILED_START = '[data-runtime-failed]'

/** Text of `place` is selected: a focus given to a text field would drop the selection before it is copied. */
export function textSelectedIn(place: Element): boolean {
  const selection = document.getSelection()
  return selection !== null && !selection.isCollapsed && place.contains(selection.anchorNode)
}
