// The library keys' commands and their default rows in the keymap's `libraryScreen` area, each for the library slot holding the focus:
//   back and forward of its number (Alt+← →), Refresh (F5) and the search box (Ctrl+F). Window-only commands (no `help`) — the LLM
//   goes back and forward with the shell's bus commands `libraryView.back` / `forward {number}`, the very handlers these reach,
//   refreshes with `library.refresh` and searches with `library.list {query}`.

import { focusedLibraryNumber, focusedLibrarySlot } from '../../../commands/focusScope'
import { getCommand, register, type Command, type KeyContext } from '../../../commands/registry'
import { t } from '../../../i18n'
import { AREA, isTypingTarget } from '../../../keymap/areas'
import { isMacPlatform } from '../../../keymap/platform'
import { registerDefaultKeybindings, type DefaultRowInput } from '../../../keymap/rows'
import { libraryActions } from '../libraryActions'

/** Command ids of the library screen's keys. */
export const LIBRARY_COMMANDS = {
  back: 'libraryScreen.back',
  forward: 'libraryScreen.forward',
  refresh: 'libraryScreen.refresh',
  find: 'libraryScreen.find',
} as const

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

const inLibrary = (): boolean => focusedLibraryNumber() !== null
/** Back and forward leave their key to a text field (Alt+← ·→ there); Refresh and Find do not — a field has no use for F5 or Ctrl+F. */
const inLibraryNotTyping = (ctx: KeyContext): boolean => inLibrary() && !isTypingTarget(ctx.target)

const COMMANDS: Command[] = [
  { id: LIBRARY_COMMANDS.back, title: () => t('library.back'), category: 'library', when: inLibraryNotTyping, run: () => step('back') },
  { id: LIBRARY_COMMANDS.forward, title: () => t('library.forward'), category: 'library', when: inLibraryNotTyping, run: () => step('forward') },
  { id: LIBRARY_COMMANDS.refresh, title: () => t('libraryList.refresh'), category: 'library', when: inLibrary, run: () => toList(l => l.refresh()) },
  { id: LIBRARY_COMMANDS.find, title: () => t('libraryList.search'), category: 'library', when: inLibrary, run: () => toList(l => l.find()) },
]

/** Registers the commands once per window; a later call does nothing. */
export function registerListCommands(): void {
  for (const command of COMMANDS) if (getCommand(command.id) === undefined) register(command)
}

/**
 * PRD R14 · R50: the library's history — Alt+← → as Explorer, Cmd+[ ] as Finder — and Refresh and the search box, anywhere in a library
 * slot. Taking the key also stops the webview's own history navigation, reload and find.
 */
export function libraryKeyRows(mac: boolean): DefaultRowInput[] {
  const area = AREA.libraryScreen
  return [
    { key: mac ? 'meta+[' : 'alt+left', area, command: LIBRARY_COMMANDS.back },
    { key: mac ? 'meta+]' : 'alt+right', area, command: LIBRARY_COMMANDS.forward },
    { key: mac ? 'meta+r' : 'f5', area, command: LIBRARY_COMMANDS.refresh },
    { key: mac ? 'meta+f' : 'ctrl+f', area, command: LIBRARY_COMMANDS.find },
  ]
}

registerDefaultKeybindings(libraryKeyRows(isMacPlatform()))
