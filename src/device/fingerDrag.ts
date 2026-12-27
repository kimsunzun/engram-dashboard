// A finger starts no HTML5 drag: Chromium on Android starts one on the long press that opens the menu, and sends the contextmenu right after it
//   (measured, WebView 124). What dragging does has menu items there. A mouse on the same device drags.
// ★By the press, not by the devices present★: an emulator, and a phone with a pen, report a fine pointer beside the finger.

import { coarsePointer } from './pointer'

/** Returns = stop. One listener for every draggable of the page, ours and the libraries'. */
export function installFingerDragOff(): () => void {
  let byFinger = false
  const onDown = (e: PointerEvent) => {
    byFinger = e.pointerType === 'touch'
  }
  const onStart = (e: DragEvent) => {
    // On a PC with a touch screen too the mouse is the main pointer: there are no menu items to drag with instead.
    if (!byFinger || !coarsePointer()) return
    e.preventDefault()
    e.stopImmediatePropagation()
  }
  window.addEventListener('pointerdown', onDown, true)
  window.addEventListener('dragstart', onStart, true)
  return () => {
    window.removeEventListener('pointerdown', onDown, true)
    window.removeEventListener('dragstart', onStart, true)
  }
}
