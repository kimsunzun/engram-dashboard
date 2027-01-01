// The terminals drawn in this window, found from an element inside them: `Terminal` lives in its slot (`TerminalView.tsx`), and the keymap's commands know
//   only the element that has the focus.

export interface TerminalClipboard {
  hasSelection(): boolean
  /** The selected text as it is copied: blanks at a line's end are cut, so it is `''` also for a selection of blanks. */
  selection(): string
  clearSelection(): void
  /** A paste key was pressed here, and the browser's paste event for it comes next: its text goes in after a syllable that is still composed. */
  pasteKey(): void
  /** Whether PowerShell answers Ctrl+V here itself. */
  shellPastes(): boolean
  /** Sends that key to it, after a syllable that is still composed. */
  pasteByShell(): void
}

const terminals = new WeakMap<Element, TerminalClipboard>()

/** `element` holds the terminal; the returned call takes it out again. */
export function registerTerminal(element: Element, terminal: TerminalClipboard): () => void {
  terminals.set(element, terminal)
  return () => {
    if (terminals.get(element) === terminal) terminals.delete(element)
  }
}

/** The terminal `inside` is in. */
export function terminalOf(inside: Element | null): TerminalClipboard | null {
  for (let at = inside; at !== null; at = at.parentElement) {
    const terminal = terminals.get(at)
    if (terminal) return terminal
  }
  return null
}
