// ADR-0530 decision 1 (ui-rules R23): a non-modal popup that takes the focus when it opens is a registered open popup while it is open, and
//   closes once the focus goes to an element outside it and its owner. So Esc closes it from the body too — where the focus falls after a
//   press on the popup's padding, or when its focused element goes away — and the `global` Esc row never sees a terminal or a text input.
// A press outside, the tab being hidden and a phone's Back stay the popup's own. A menu has all of this in `ContextMenu` (`useMenuFocus`).

import { useLayoutEffect, useRef, type RefObject } from 'react'

import type { KeyContext } from '../../commands/registry'
import { registerOpenPopup } from '../../keymap/openPopups'
import { provideWidgetHandler } from '../../keymap/widgetHandlers'

export interface NonModalPopupOptions {
  /** The popup's element, in the page while `open`; it carries `data-engram-overlay` (the keymap's `popup` area). */
  popup: RefObject<HTMLElement | null>
  /** What opened it, if the popup stays open with the focus there. It holds no terminal and no text input (ADR-0530). */
  owner?: RefObject<HTMLElement | null>
  /** `false` = closed, or a dialog of its own is over it: the focus going there closes nothing. */
  open: boolean
  /** Esc, through the keymap's `popup.close`. */
  onEscape: (ctx: KeyContext) => void
  /** The focus went elsewhere, and stays there. */
  onFocusLeft: () => void
}

export function useNonModalPopup({ popup, owner, open, onEscape, onFocusLeft }: NonModalPopupOptions): void {
  const latest = useRef({ onEscape, onFocusLeft })
  latest.current = { onEscape, onFocusLeft }
  // A layout effect: its cleanup runs before a dialog opened in the same commit takes the focus.
  useLayoutEffect(() => {
    const element = popup.current
    if (!open || element === null) return
    const close = (ctx: KeyContext) => latest.current.onEscape(ctx)
    const unregister = registerOpenPopup(element, close)
    const release = provideWidgetHandler(element, 'popup.close', close)
    const onFocusIn = (e: FocusEvent) => {
      const target = e.target as Node
      if (!element.contains(target) && !owner?.current?.contains(target)) latest.current.onFocusLeft()
    }
    document.addEventListener('focusin', onFocusIn)
    return () => {
      unregister()
      release()
      document.removeEventListener('focusin', onFocusIn)
    }
  }, [popup, owner, open])
}
