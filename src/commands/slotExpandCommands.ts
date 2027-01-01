// `slot.toggleExpand` — Ctrl+Shift+Enter: the slot fills its tab, and all slots of the tab again. An LLM names the state it wants with the bus's
//   `slot.expand` · `slot.collapse`. The state is the shell's.
// ADR-0574

import { t } from '../i18n'
import { AREA } from '../keymap/areas'
import { registerDefaultKeybindings } from '../keymap/rows'
import { useViewStore } from '../store/viewStore'
import { requireCoords } from './args'
import { register } from './registry'
import { registerSlotMenu } from './slotMenu'

const ID = 'slot.toggleExpand'

register({
  id: ID,
  title: () => t('slot.toggleExpand'),
  category: 'slot',
  oncePerPress: true,
  help: {
    summary:
      "Lets that slot fill its tab, or shows all slots of the tab again when it does already. Reply = {expanded}: whether it fills the tab now; false too, with nothing changed, for a slot that cannot (only one with an agent, a terminal or nothing can, and not the tab's only slot).",
    effect: 'write',
    args: {
      viewId: { type: 'string', description: 'Tab id (UUID) — given by tab.list.' },
      slotId: { type: 'string', description: 'Slot id (UUID) — given by slot.resolveSpatial.' },
    },
    required: ['viewId', 'slotId'],
  },
  run: async args => {
    const { viewId, slotId } = requireCoords(args, ID)
    return { expanded: await useViewStore.getState().toggleSlotExpand(viewId, slotId) }
  },
})

// Not on '*': only these slots can fill a tab.
for (const target of ['empty', 'agent', 'terminal'] as const) {
  registerSlotMenu(target, [
    {
      commandId: ID,
      group: 'slot-ops',
      order: 25,
      pcOnly: true,
      label: ctx => (ctx.expanded ? t('slot.collapse') : t('slot.expand')),
      enabled: ctx => !ctx.alone,
    },
  ])
}

// Orca "Expand / collapse pane" (Mod+Shift+Enter), iTerm2 "Maximize Active Pane" (Cmd+Shift+Enter) — in a terminal too, whose program does not get it there either.
registerDefaultKeybindings([{ key: 'ctrl+shift+enter', area: AREA.global, command: ID }])
