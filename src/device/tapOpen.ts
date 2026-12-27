// One tap does what a double click does: a row that a click selects and a double click opens does both on a tap; with a mouse nothing changes.
// ★One memory for the whole page★: a tap that enters a folder puts another row under the finger, and the second half of a double tap, or the
//   dblclick after it, would open that one.

import type { MouseEvent } from 'react'

import { byTouch } from './pointer'

/** Android's double-tap timeout (`ViewConfiguration.getDoubleTapTimeout`). */
export const DOUBLE_TAP_MS = 300

let tappedAt = -Infinity
let lastByTouch = false

/** The click and double-click handlers of such a row. */
export function tapOpens<E extends HTMLElement>(
  select: (e: MouseEvent<E>) => void,
  open: () => void,
): { onClick: (e: MouseEvent<E>) => void; onDoubleClick: () => void } {
  return {
    onClick: e => {
      lastByTouch = byTouch(e)
      if (!lastByTouch) {
        select(e)
        return
      }
      const second = e.timeStamp - tappedAt < DOUBLE_TAP_MS
      tappedAt = e.timeStamp
      if (second) return
      select(e)
      open()
    },
    // A dblclick does not say what made it, so the click before it does.
    onDoubleClick: () => {
      if (!lastByTouch) open()
    },
  }
}

/** Tests only: forget the last tap. */
export function resetTapsForTest(): void {
  tappedAt = -Infinity
  lastByTouch = false
}
