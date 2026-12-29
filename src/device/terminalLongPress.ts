// A long press on a terminal opens the slot's menu only (`LayoutLeaf.tsx`). xterm answers the same event as a mouse's right press: it moves its input under the
//   finger and focuses it, so the on-screen keyboard would come up with the menu and again after it (ui-rules R45), and the next long press there would be one on a
//   text field.

import { fingerPress } from './presses'

/** `container` holds xterm's element. Returns = stop. */
export function keepLongPress(container: HTMLElement): () => void {
  const onContextMenu = (e: MouseEvent): void => {
    if (e.target === container || !fingerPress()) return
    e.preventDefault()
    e.stopPropagation()
    // The same event, from above xterm.
    container.dispatchEvent(new MouseEvent('contextmenu', { bubbles: true, cancelable: true, clientX: e.clientX, clientY: e.clientY }))
  }
  container.addEventListener('contextmenu', onContextMenu, true)
  return () => container.removeEventListener('contextmenu', onContextMenu, true)
}
