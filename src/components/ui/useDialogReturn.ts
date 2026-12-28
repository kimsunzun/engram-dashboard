// Where the focus goes once a dialog has closed. ★It stands at the host★ — what mounts the dialog, not the dialog itself (ADR-0484 decision 1); a host that
//   asks through `useConfirm` has it there. Menus and popups have theirs in `usePopup.ts`.
// - Back to what had the focus when the dialog opened; when that has gone or cannot take it, to what the host names: its row, its button, its tree.
// - ★What had the focus often goes a moment later★ — the act of the answer takes its row or button away. While the focus is still on it the host sees
//   that and names the next place then. It sees what its own renders draw; a list that hands the focus on by itself comes first.
// - Never away from where the act of an answer put it, never into a tab that is not shown, never out of a dialog that is open now (`mayTakeFocus`).
// - Over another dialog it goes to the very element of that dialog, also when the dialog, on top again, has placed the focus by itself (`onTopAgain`).
// ★A new host is a row of the table in `dialogReturn.test.tsx`★, whose last tests fail for a dialog tag that no row counts.
// ADR-0484

import { useEffect, useLayoutEffect, useRef } from 'react'

import { modalOpen } from './modalStack'
import { focusOnBody, returnFocus } from './returnFocus'
import { useTabShown } from './tabShown'

export interface DialogReturn {
  /** Another element than the one that has the focus as the dialog opens; read then. */
  opener?: Element | null
  /** Where the focus goes when the opener cannot take it, or goes with the focus on it; absent = nowhere. */
  fallback?: () => HTMLElement | null
}

/** `open` = the host shows its dialog now; one that takes the place of another without a gap is the same opening. */
export function useDialogReturn(open: boolean, { opener, fallback }: DialogReturn = {}): void {
  const tabShown = useTabShown()
  const latest = useRef({ fallback, tabShown })
  latest.current = { fallback, tabShown }
  const before = useRef<{ opener: Element | null } | null>(null)
  // Read in render, before the dialog's modal layer makes the opener inert (and drops its focus).
  if (open && before.current === null) before.current = { opener: opener ?? document.activeElement }
  /** The opener, from the return until the focus leaves it. */
  const given = useRef<Element | null>(null)
  // Read in render, while what this commit takes away is still there.
  if (given.current?.contains(document.activeElement) !== true) given.current = null
  const held = given.current !== null

  useLayoutEffect(() => {
    if (!held || !focusOnBody()) return
    given.current = null
    if (latest.current.tabShown) returnFocus(null, null, latest.current.fallback)
  })
  // Passive: the dialog has unmounted by then, and the window takes the focus again.
  useEffect(() => {
    const opening = before.current
    if (open || opening === null) return
    before.current = null
    if (!latest.current.tabShown || !(focusOnBody() || modalOpen())) return
    returnFocus(opening.opener, null, latest.current.fallback)
    // In a dialog beneath, the focus is that dialog's, and its host's once it closes.
    if (!focusOnBody() && !modalOpen() && opening.opener?.contains(document.activeElement)) given.current = opening.opener
  }, [open])
}
