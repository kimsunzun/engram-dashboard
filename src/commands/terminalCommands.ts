// `terminal.copy` · `terminal.paste` · `terminal.pasteByShell`: the clipboard keys of a terminal, as VS Code has them, and Windows Terminal where VS Code has
//   none (Ctrl+Insert, Shift+Insert), and Copy and Paste of its slot's menu. Window-only (no `help`): an agent's run is refused, because the clipboard is the
//   person's and may hold a password.
// ★From its key `terminal.paste` puts nothing into the terminal itself★: the key is the browser's paste key, and the paste event that follows is taken by the
//   terminal (`components/slot/terminal/useTerminalPaste.tsx`). So no permission is asked, and keys typed after it arrive after the text. The menu raises no
//   such event, so from there the command reads the clipboard.
// ADR-0584

import { slotFrame } from '../components/preset/draftClose'
import { PASTE_COMMAND } from '../components/slot/terminal/pasteRule'
import { terminalIn, terminalOf, type TerminalClipboard } from '../components/slot/terminal/terminals'
import { isPhone } from '../device/phone'
import { t } from '../i18n'
import { AREA } from '../keymap/areas'
import { isMacPlatform, isWindowsPlatform } from '../keymap/platform'
import { registerDefaultKeybindings, type DefaultRowInput } from '../keymap/rows'
import { copyText } from '../lib/copyText'
import { readClipboardText } from '../lib/readClipboardText'
import { badArgument, pageId } from './args'
import { CommandFailure, register, type CommandArgs, type KeyContext, type RunContext } from './registry'
import { registerSlotMenu } from './slotMenu'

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
      `[${id}] only a person copies from or pastes into a terminal: the clipboard is theirs. An agent reads a terminal with the daemon's GetSnapshot and writes into it with WriteStdin (__ENGRAM_AGENT__.getSnapshot · writeStdin)`,
    )
  }
}

/** The terminal the key was pressed in. */
function pressedIn(id: string, context: RunContext | undefined): TerminalClipboard {
  requirePerson(id, context)
  const terminal = context.key === undefined ? null : terminalOf(context.key.target)
  if (terminal === null) throw new Error(`[${id}] runs only from a key pressed in a terminal`)
  return terminal
}

/** The terminal of the slot whose menu was open; `null` = the slot shows another thing by now. */
function terminalOfMenu(id: string, args: CommandArgs | undefined): TerminalClipboard | null {
  if (typeof args?.slotId !== 'string') throw badArgument(`[${id}] slotId required — it runs only from a key pressed in a terminal and from the menu of its slot`)
  return terminalIn(slotFrame(pageId(args.slotId)))
}

register({
  id: COPY,
  title: () => t('terminal.copy'),
  category: 'terminal',
  // The repeats of a held Ctrl+C that copied must not interrupt the program.
  oncePerPress: true,
  requires: ['slotId'],
  // `clear` is the row of Ctrl+C, which is also the program's: without a selection it goes there. Any other key is the app's alone.
  when: ({ args, target }: KeyContext) => args.clear !== true || terminalOf(target)?.hasSelection() === true,
  run: async (args, context) => {
    requirePerson(COPY, context)
    const terminal = context.key === undefined ? terminalOfMenu(COPY, args) : pressedIn(COPY, context)
    if (terminal === null) return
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
  requires: ['slotId'],
  keepsDefault: true,
  run: async (args, context) => {
    requirePerson(PASTE_COMMAND, context)
    if (context.key !== undefined) return void pressedIn(PASTE_COMMAND, context)
    const terminal = terminalOfMenu(PASTE_COMMAND, args)
    // Before the read: whoever the slot shows when the text is there may be another agent.
    const target = terminal?.pasteTarget() ?? null
    if (terminal === null || target === null) return
    const text = await readClipboardText(PASTE_COMMAND)
    if (text === null) throw new Error(t('terminal.pasteUnreadable'))
    terminal.paste(text, target)
  },
})

register({
  id: PASTE_BY_SHELL,
  title: () => t('terminal.pasteByShell'),
  category: 'terminal',
  noKeyRows: PASTE_KEEPS_ITS_KEYS,
  keyShownFor: PASTE_COMMAND,
  when: ({ target }: KeyContext) => terminalOf(target)?.shellPastes() === true,
  run: (_args, context) => pressedIn(PASTE_BY_SHELL, context).pasteByShell(),
})

/**
 * The default rows where the page runs. A phone has the keys of Linux, and Ctrl+V: xterm would send that one to the program, which pastes the PC's clipboard.
 * The menu shows the first row of a command (`keyForCommand`): for Copy the key that keeps the selection too, as in VS Code.
 */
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

// VS Code's terminal menu has Copy and Paste at its top, in a group of their own (`terminalMenus.ts`).
registerSlotMenu('agent', [
  { commandId: COPY, group: 'clipboard', order: 10, shown: ctx => ctx.terminal !== undefined, enabled: ctx => ctx.terminal?.selected === true },
  { commandId: PASTE_COMMAND, group: 'clipboard', order: 20, shown: ctx => ctx.terminal !== undefined, enabled: ctx => ctx.terminal?.takesPaste === true },
])
