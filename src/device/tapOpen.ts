// One tap does what a double click does: a row that a click selects and a double click opens does both on a tap; with a mouse nothing changes.
// ★A tap that dismisses does not open★: closing a popup or a name field by a tap beside it lands on a row most of the time, and opening an agent's
//   row starts the agent. It selects, as a mouse's click there does.
// ★The rest of a double tap opens nothing★, wherever its first half was: a tap that enters a folder puts another row under the finger.

import type { MouseEvent } from 'react'

import { byFinger, fingerPress, pressDismissed, secondTap } from './presses'

/** The click and double-click handlers of such a row. `openByTap` = what a tap does instead of `open`, where a tap does more than the double click. */
export function tapOpens<E extends HTMLElement>(
  select: (e: MouseEvent<E>) => void,
  open: () => void,
  openByTap: () => void = open,
): { onClick: (e: MouseEvent<E>) => void; onDoubleClick: () => void } {
  return {
    onClick: e => {
      if (!byFinger(e)) {
        select(e)
        return
      }
      if (secondTap()) return
      select(e)
      if (!pressDismissed()) openByTap()
    },
    // A control inside the row stops its click, not the dblclick after it.
    onDoubleClick: () => {
      if (!fingerPress()) open()
    },
  }
}
