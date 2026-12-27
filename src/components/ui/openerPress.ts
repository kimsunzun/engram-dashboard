// A second press on the button that opened a menu or popup closes it. ★Every such button goes through this★ unless its popup leaves the button
//   out of the presses it closes on: the popup closes on the press outside it (its mousedown), before the click of that same press comes — and that click must not open it again.

import { useRef, type MouseEvent } from 'react'

export interface OpenerPress {
  /** For the button. The pointerdown, which comes before the mousedown that closes the popup. */
  onPointerDown: () => void
  /** Asked in the button's click: this press has closed the popup, so it opens nothing. */
  closes: (e: MouseEvent) => boolean
}

/** `open` = the button's popup is open now. */
export function useOpenerPress(open: boolean): OpenerPress {
  const openAtPress = useRef(false)
  return {
    onPointerDown: () => {
      openAtPress.current = open
    },
    // `detail` 0 = Enter or Space, which no pointer press came before.
    closes: e => e.detail !== 0 && openAtPress.current,
  }
}
