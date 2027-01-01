// `terminal.copy` · `terminal.paste` · `terminal.pasteByShell`: the clipboard keys of a terminal, as VS Code has them, and Windows Terminal where VS Code has
//   none (Ctrl+Insert, Shift+Insert). Keys only: a run without one is refused, and no menu has them. Window-only (no `help`): an agent's run is refused,
//   because the clipboard is the person's and may hold a password.
// ★All three also run while a syllable is composed★: the original's keys do. A copy leaves the composition alone, and a Ctrl+C without a selection goes on to
//   the program as at any other time.
// ★`terminal.paste` puts nothing into the terminal itself★: the key is the browser's paste key, and the paste event that follows is taken by the terminal
//   (`components/slot/terminal/useTerminalPaste.tsx`). So no permission is asked, and keys typed after it arrive after the text.
// ADR-0584 · ADR-0597

import { PASTE_COMMAND } from '../components/slot/terminal/pasteRule'
import { terminalOf, type TerminalClipboard } from '../components/slot/terminal/terminals'
import { isPhone } from '../device/phone'
import { t } from '../i18n'
import { AREA } from '../keymap/areas'
import { isMacPlatform, isWindowsPlatform } from '../keymap/platform'
import { registerDefaultKeybindings, type DefaultRowInput } from '../keymap/rows'
import { copyText } from '../lib/copyText'
import { CommandFailure, register, type KeyContext, type RunContext } from './registry'

const COPY = 'terminal.copy'
const PASTE_BY_SHELL = 'terminal.pasteByShell'

const PASTE_KEEPS_ITS_KEYS =
  "a paste cannot be bound to a key: on another one the browser raises no paste, and it would put the person's clipboard into a terminal unawares. Its own keys can be unbound and reset"

/** An agent's run is refused. */
// ADR-0584 decision 5 · ADR-0055
function requirePerson(id: string, context: RunContext | undefined): asserts context is RunContext {
  if (!context?.human) {
    throw new CommandFailure(
      'CONFLICT',
      `[${id}] only a person copies from or pastes into a terminal: the clipboard is theirs. An agent reads another agent's terminal with the daemon's GetSnapshot and writes into it with WriteStdin (__ENGRAM_AGENT__.getSnapshot · writeStdin); a plain terminal (PowerShell, Command Prompt) it neither reads nor types into`,
    )
  }
}

/** The terminal the key was pressed in; a run without one is refused, a person's too. */
// ADR-0597
function pressedIn(id: string, context: RunContext | undefined): TerminalClipboard {
  requirePerson(id, context)
  const terminal = context.key === undefined ? null : terminalOf(context.key.target)
  if (terminal === null) throw new Error(`[${id}] runs only from a key pressed in a terminal`)
  return terminal
}

register({
  id: COPY,
  title: () => t('terminal.copy'),
  category: 'terminal',
  // The repeats of a held Ctrl+C that copied must not interrupt the program.
  oncePerPress: true,
  whileComposing: true,
  // `clear` is the row of Ctrl+C, which is also the program's: without a selection it goes there. Any other key is the app's alone.
  when: ({ args, target }: KeyContext) => args.clear !== true || terminalOf(target)?.hasSelection() === true,
  run: async (args, context) => {
    const terminal = pressedIn(COPY, context)
    const text = terminal.selection()
    if (text !== '' && !(await copyText(text, COPY))) throw new Error(t('terminal.copyRefused'))
    if (args?.clear === true) terminal.clearSelection()
  },
})

register({
  id: PASTE_COMMAND,
  title: () => t('terminal.paste'),
  category: 'terminal',
  noKeyRows: PASTE_KEEPS_ITS_KEYS,
  keepsDefault: true,
  whileComposing: true,
  run: (_args, context) => pressedIn(PASTE_COMMAND, context).pasteKey(),
})

register({
  id: PASTE_BY_SHELL,
  title: () => t('terminal.pasteByShell'),
  category: 'terminal',
  noKeyRows: PASTE_KEEPS_ITS_KEYS,
  whileComposing: true,
  when: ({ target }: KeyContext) => terminalOf(target)?.shellPastes() === true,
  run: (_args, context) => pressedIn(PASTE_BY_SHELL, context).pasteByShell(),
})

/** The default rows where the page runs. A phone has the keys of Linux, and Ctrl+V: xterm would send that one to the program, which pastes the PC's clipboard. */
export function terminalKeyRows(at: { windows: boolean; mac: boolean; phone: boolean }): DefaultRowInput[] {
  const row = (key: string, command: string, args?: { clear: true }): DefaultRowInput => ({ key, area: AREA.terminal, command, ...(args ? { args } : {}) })
  if (at.windows && !at.phone) {
    return [
      row('ctrl+shift+c', COPY),
      row('ctrl+c', COPY, { clear: true }),
      row('ctrl+insert', COPY),
      row('ctrl+v', PASTE_COMMAND),
      row('ctrl+shift+v', PASTE_COMMAND),
      row('shift+insert', PASTE_COMMAND),
      // Below the other Ctrl+V row: the later one is tried first, and that one holds where this does not.
      row('ctrl+v', PASTE_BY_SHELL),
    ]
  }
  if (at.mac) return []
  return [row('ctrl+shift+c', COPY), row('ctrl+shift+v', PASTE_COMMAND), ...(at.phone ? [row('ctrl+v', PASTE_COMMAND)] : [])]
}

registerDefaultKeybindings(terminalKeyRows({ windows: isWindowsPlatform(), mac: isMacPlatform(), phone: isPhone() }))
