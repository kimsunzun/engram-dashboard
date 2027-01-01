// Plain terminals (PowerShell, Command Prompt) in the slot menu: New content ▸ Terminal ▸ a new one of either, or one of the open ones that no slot shows.
// The way of an agent is the bus's `terminal.open` (`src-tauri/src/bus/`), so none of these has `help`.
// ★No `leaves` and no question★: the shell opens a terminal in an empty slot only and refuses any other, so nothing is taken off the page.
// ADR-0603

import type { ShellKind } from '../api/types'
import { openTerminalHere } from '../components/slot/openTerminalHere'
import { shellName } from '../components/slot/shellName'
import { t } from '../i18n'
import { useTerminalPickerStore } from '../store/terminalPickerStore'
import { useViewStore } from '../store/viewStore'
import { requireCoords, SLOT_COORDS } from './args'
import { register } from './registry'
import type { SlotMenuItem } from './slotMenu'

function registerOpening(id: string, shell: ShellKind): string {
  register({
    id,
    title: () => t('terminal.openShell', { shell: shellName(shell) }),
    category: 'slot',
    requires: SLOT_COORDS,
    // ADR-0066: from a key, a frame that is not a content slot (the agent tree) is no target — the focused slot is used.
    placesContent: true,
    oncePerPress: true,
    // ADR-0577: only a person's choice moves the focus.
    run: (args, context) => {
      const { viewId, slotId } = requireCoords(args, id)
      return (context?.human ? openTerminalHere : useViewStore.getState().openTerminal)(viewId, slotId, { shell })
    },
  })
  return id
}

const OPEN_POWERSHELL = registerOpening('slot.fill.powerShell', 'PowerShell')
const OPEN_COMMAND_PROMPT = registerOpening('slot.fill.commandPrompt', 'Cmd')

export const SHOW_OPEN_TERMINAL = 'slot.fill.openTerminal'
register({
  id: SHOW_OPEN_TERMINAL,
  title: () => t('terminal.openTerminals'),
  category: 'slot',
  requires: SLOT_COORDS,
  // ADR-0066: as above.
  placesContent: true,
  run: args => {
    const { viewId, slotId } = requireCoords(args, SHOW_OPEN_TERMINAL)
    useTerminalPickerStore.getState().open(viewId, slotId)
  },
})

/** New content ▸ Terminal. With none of its rows there it is not there either: on a system without these shells while every open terminal has its slot. */
export const TERMINAL_SUBMENU: SlotMenuItem = {
  id: 'slot.newContent.terminal',
  title: () => t('slot.newContentTerminal'),
  group: 'content',
  order: 35,
  children: [
    { commandId: OPEN_POWERSHELL, group: 'content', order: 10, label: () => shellName('PowerShell'), shown: ctx => ctx.opensShells === true },
    { commandId: OPEN_COMMAND_PROMPT, group: 'content', order: 20, label: () => shellName('Cmd'), shown: ctx => ctx.opensShells === true },
    { commandId: SHOW_OPEN_TERMINAL, group: 'content', order: 30, shown: ctx => ctx.unshownTerminals === true },
  ],
}
