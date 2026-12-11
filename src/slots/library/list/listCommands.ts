// The library keys' commands (`LIBRARY_COMMANDS` in `src/commands/keybindings.ts`), each for the library slot holding the focus:
//   back and forward of its number (Alt+← →), Refresh (F5) and the search box (Ctrl+F). Window-only commands (no `help`) — the LLM
//   goes back and forward with the shell's bus commands `libraryView.back` / `forward {number}`, the very handlers these reach,
//   refreshes with `library.refresh` and searches with `library.list {query}`.

import { focusedLibraryNumber, focusedLibrarySlot } from '../../../commands/focusScope'
import { LIBRARY_COMMANDS } from '../../../commands/keybindings'
import { getCommand, register, type Command } from '../../../commands/registry'
import { t } from '../../../i18n'
import { libraryActions } from '../libraryActions'

/** What a mounted list does for Refresh and Ctrl+F. */
export interface ListKeyHandlers {
  refresh(): void
  find(): void
}

const lists = new Map<Element, ListKeyHandlers>()

/** Hands the keys of the library slot `slot` to its list; the returned release takes them back. */
export function attachListKeys(slot: Element, handlers: ListKeyHandlers): () => void {
  lists.set(slot, handlers)
  return () => {
    if (lists.get(slot) === handlers) lists.delete(slot)
  }
}

/** Resolves whether it moved; `false` also when no library slot holds the focus. */
function step(direction: 'back' | 'forward'): Promise<boolean> {
  const number = focusedLibraryNumber()
  if (number === null) return Promise.resolve(false)
  const actions = libraryActions(number)
  return direction === 'back' ? actions.back() : actions.forward()
}

/** `false` when the focused library slot has no list to take it. */
function toList(act: (list: ListKeyHandlers) => void): boolean {
  const slot = focusedLibrarySlot()
  const list = slot ? lists.get(slot) : undefined
  if (!list) return false
  act(list)
  return true
}

const COMMANDS: Command[] = [
  { id: LIBRARY_COMMANDS.back, title: () => t('library.back'), category: 'library', run: () => step('back') },
  { id: LIBRARY_COMMANDS.forward, title: () => t('library.forward'), category: 'library', run: () => step('forward') },
  { id: LIBRARY_COMMANDS.refresh, title: () => t('libraryList.refresh'), category: 'library', run: () => toList(l => l.refresh()) },
  { id: LIBRARY_COMMANDS.find, title: () => t('libraryList.search'), category: 'library', run: () => toList(l => l.find()) },
]

/** Registers the commands once per window; a later call does nothing. */
export function registerListCommands(): void {
  for (const command of COMMANDS) if (getCommand(command.id) === undefined) register(command)
}
