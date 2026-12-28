// Where the focus goes once a dialog has closed. ★It stands at the host★ — what mounts the dialog, not the dialog itself (ADR-0484 decision 1); a host that
//   asks through `useConfirm` has it there. Menus and popups have theirs in `usePopup.ts`.
// - Back to what had the focus when the dialog opened; when that has gone or cannot take it, to what the host names: its row, its button, its tree.
// - Never away from where the act of an answer put it, never into a tab that is not shown, never out of a dialog that is open now (`mayTakeFocus`).
// - Over another dialog it goes to the very element of that dialog, also when the dialog, on top again, has placed the focus by itself (`onTopAgain`).
// ★What had the focus can still go after that★, when the act of the answer takes its row away: that is the list's to see.
// ★A new host is a row of the table in `dialogReturn.test.tsx`★, which finds one without it.
// ADR-0484

import { useEffect, useRef } from 'react'

import { modalOpen } from './modalStack'
import { focusOnBody, returnFocus } from './returnFocus'
import { useTabShown } from './tabShown'

export interface DialogReturn {
  /** Another element than the one that had the focus as the dialog opened; `null` = that one. */
  opener?: () => Element | null
  /** Where the focus goes when the opener cannot take it; absent = nowhere. */
  fallback?: () => HTMLElement | null
}

/** `open` = the host shows its dialog now; one that takes the place of another without a gap is the same opening. */
export function useDialogReturn(open: boolean, options: DialogReturn = {}): void {
  const tabShown = useTabShown()
  const latest = useRef({ ...options, tabShown })
  latest.current = { ...options, tabShown }
  const before = useRef<{ focused: Element | null } | null>(null)
  // Read in render, before the dialog's modal layer makes the opener inert (and drops its focus).
  if (open && before.current === null) before.current = { focused: document.activeElement }
  // Passive: the dialog has unmounted by then, and the window takes the focus again.
  useEffect(() => {
    const opening = before.current
    if (open || opening === null) return
    before.current = null
    const { opener, fallback, tabShown } = latest.current
    if (tabShown && (focusOnBody() || modalOpen())) returnFocus(opener?.() ?? opening.focused, null, fallback)
  }, [open])
}
