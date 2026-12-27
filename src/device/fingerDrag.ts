// A finger starts no HTML5 drag: Chromium on Android starts one on the long press that opens the menu, and sends the contextmenu right after it
//   (measured, WebView 124). What dragging does has menu items there. A mouse on the same device drags.
// ★By the press, not by the devices present★: an emulator, and a phone with a pen, report a fine pointer beside the finger.

import { fingerPress } from './presses'

/** Returns = stop. One listener for every draggable of the page, ours and the libraries'. */
export function installFingerDragOff(): () => void {
  const onStart = (e: DragEvent) => {
    if (!fingerPress()) return
    e.preventDefault()
    e.stopImmediatePropagation()
  }
  window.addEventListener('dragstart', onStart, true)
  return () => window.removeEventListener('dragstart', onStart, true)
}
