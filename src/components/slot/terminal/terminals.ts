// The terminals drawn in this window, found from an element inside them: `Terminal` lives in its slot (`TerminalSlot.tsx`), and the keymap's commands know
//   only the element that has the focus.

/** The agent a paste is for, fixed when the person asks for it: its clipboard text and its answer can come when the slot shows something else. */
export interface PasteTarget {
  agentId: string
  /** Counts the runs of an agent shown in this terminal: a restarted agent is another one. */
  run: number
}

export interface TerminalClipboard {
  /** The selected text, `''` without one. */
  selection(): string
  clearSelection(): void
  /** Whom a paste would reach now; `null` = nobody: the agent is gone, its input is off, or what its program has switched on is not known yet. */
  pasteTarget(): PasteTarget | null
  /** Pastes `text` by the one rule (`pasteRule.ts`), asking first where it says so. Nothing when `target` is no longer who is shown. */
  paste(text: string, target: PasteTarget): void
  /** Whether PowerShell answers Ctrl+V here itself. */
  shellPastes(): boolean
  /** Sends that key to it. */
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
