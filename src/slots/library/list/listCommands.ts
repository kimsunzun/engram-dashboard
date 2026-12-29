// The library keys' commands and their default rows in the keymap's `libraryScreen` area, each for the library slot holding the focus:
//   back and forward of its number (Alt+← →), Refresh (F5), the search box (Ctrl+F) and the name field of the focused row (F2). Window-only
//   commands (no `help`) — the LLM goes back and forward with the shell's bus commands `libraryView.back` / `forward {number}`, the very
//   handlers these reach, refreshes with `library.refresh`, searches with `library.list {query}` and renames with `library.rename`.

import { focusedLibraryNumber, focusedLibrarySlot, libraryNumberAround } from '../../../commands/focusScope'
import { CommandFailure, getCommand, register, type Command, type CommandArgs, type KeyContext } from '../../../commands/registry'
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
  rename: 'libraryScreen.rename',
} as const

/** What a mounted list does for its key commands. */
export interface ListKeyHandlers {
  refresh(): void
  find(): void
  /**
   * Opens the name field on the row at `path`, absent = the focused one; `false` when the list shows no such row or it keeps its name.
   * `byPerson` = the field takes the focus from wherever it is; for an agent no focus moves, and it throws a `CommandFailure` (CONFLICT)
   * while a person names an item in the list or the library status is not read.
   */
  rename(path: string | undefined, byPerson: boolean): boolean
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
  const list = listOf(undefined)
  if (!list) return false
  act(list)
  return true
}

/** The list of library `number`, absent = of the focused slot; `undefined` = none is mounted. */
function listOf(number: number | undefined): ListKeyHandlers | undefined {
  if (number !== undefined) return [...lists].find(([slot]) => libraryNumberAround(slot) === number)?.[1]
  const slot = focusedLibrarySlot()
  return slot ? lists.get(slot) : undefined
}

/** `{number?, path?}` — the menu names its own row; the key names none. */
function rename(args: CommandArgs = {}, byPerson: boolean): boolean {
  const { number, path } = args
  if (number !== undefined && typeof number !== 'number') throw new CommandFailure('INVALID_ARGUMENT', 'number must be a library number')
  if (path !== undefined && typeof path !== 'string') throw new CommandFailure('INVALID_ARGUMENT', 'path must be a library path')
  return listOf(number)?.rename(path, byPerson) ?? false
}

/** F2 is the list's own: the tree, the detail pane, the preset editor and a text field keep theirs. */
const onListRows = (ctx: KeyContext): boolean =>
  inLibrary() && !isTypingTarget(ctx.target) && (ctx.target?.closest('[data-library-list-body]') ?? null) !== null

const inLibrary = (): boolean => focusedLibraryNumber() !== null
/** Back and forward leave their key to a text field (Alt+← ·→ there); Refresh and Find do not — a field has no use for F5 or Ctrl+F. */
const inLibraryNotTyping = (ctx: KeyContext): boolean => inLibrary() && !isTypingTarget(ctx.target)

const COMMANDS: Command[] = [
  { id: LIBRARY_COMMANDS.back, title: () => t('library.back'), category: 'library', when: inLibraryNotTyping, run: () => step('back') },
  { id: LIBRARY_COMMANDS.forward, title: () => t('library.forward'), category: 'library', when: inLibraryNotTyping, run: () => step('forward') },
  { id: LIBRARY_COMMANDS.refresh, title: () => t('libraryList.refresh'), category: 'library', when: inLibrary, run: () => toList(l => l.refresh()) },
  { id: LIBRARY_COMMANDS.find, title: () => t('libraryList.search'), category: 'library', when: inLibrary, run: () => toList(l => l.find()) },
  {
    id: LIBRARY_COMMANDS.rename,
    title: () => t('libraryList.rename'),
    category: 'library',
    when: onListRows,
    oncePerPress: true,
    run: (args, context) => rename(args, context?.human === true),
  },
]

/** Registers the commands once per window; a later call does nothing. */
export function registerListCommands(): void {
  for (const command of COMMANDS) if (getCommand(command.id) === undefined) register(command)
}

/**
 * PRD R14 · R50: the library's history — Alt+← → as Explorer, Cmd+[ ] as Finder — and Refresh and the search box, anywhere in a library
 * slot; F2 as Explorer and VS Code, on the list. Taking the key also stops the webview's own history navigation, reload and find.
 * No rename key on a Mac yet: Finder's is Enter, which opens here.
 */
export function libraryKeyRows(mac: boolean): DefaultRowInput[] {
  const area = AREA.libraryScreen
  return [
    { key: mac ? 'meta+[' : 'alt+left', area, command: LIBRARY_COMMANDS.back },
    { key: mac ? 'meta+]' : 'alt+right', area, command: LIBRARY_COMMANDS.forward },
    { key: mac ? 'meta+r' : 'f5', area, command: LIBRARY_COMMANDS.refresh },
    { key: mac ? 'meta+f' : 'ctrl+f', area, command: LIBRARY_COMMANDS.find },
    ...(mac ? [] : [{ key: 'f2', area, command: LIBRARY_COMMANDS.rename }]),
  ]
}

registerDefaultKeybindings(libraryKeyRows(isMacPlatform()))
