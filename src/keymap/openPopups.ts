// ADR-0530: the open non-modal popup registry — element and close handler of each registered popup, most recent = topmost. Only a
//   popup that opens with focus on itself or its owner, closes as soon as focus moves outside it and its owner, and whose owner holds
//   no terminal and no text input may register: that is what keeps the `global` Esc row (`popup.close`) from ever seeing a terminal
//   or an outside text input as its target. While a dialog covers it, a popup stays registered with the focus in the dialog: the keymap
//   is paused then. A popup unregisters when it closes and in its mount effect's cleanup. No owner, scope
//   or redirect. One registry per webview (module state). `components/ui/usePopup.ts` keeps these conditions and is what registers.

export interface OpenPopup {
  element: Element
  close: () => unknown
}

const open: OpenPopup[] = []

/** Registers an open popup as the topmost. Returns = unregister (calling it again does nothing). */
export function registerOpenPopup(element: Element, close: () => unknown): () => void {
  const entry: OpenPopup = { element, close }
  open.push(entry)
  return () => {
    const i = open.indexOf(entry)
    if (i >= 0) open.splice(i, 1)
  }
}

/** The most recently registered open popup, or `undefined` when none is open. */
export function topmostOpenPopup(): OpenPopup | undefined {
  return open[open.length - 1]
}
