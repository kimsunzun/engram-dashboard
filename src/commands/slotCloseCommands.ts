// `slot.closeOrTab` — closes a slot, and the tab instead when it is the tab's only slot (Windows Terminal `closePane`: "If this is the last
//   pane, closing it closes the tab"; `slot.close` there leaves an empty slot) — and its `terminal` default row. The close itself, with what
//   it asks a person first, is `slot.close`'s or `tab.close`'s run.

import { invoke } from '@tauri-apps/api/core'

import type { ViewSnapshot } from '../api/layoutTypes'
import { slotIds } from '../components/layout/dock/dockedTree'
import { t } from '../i18n'
import { AREA } from '../keymap/areas'
import { registerDefaultKeybindings } from '../keymap/rows'
import { readWindowLabelFromHash } from '../store/viewStore'
import { requireCoords } from './args'
import { AlreadyClosed, closedIfNotFound, isAlreadyClosed, isNotFound } from './closeRefusal'
import { leavesSlot } from './leavesSlot'
import { register } from './registry'
import { runSlotClose } from './slotCommands'
import { listTabsOf, runTabClose, tagShellRejection } from './tabCommands'

const ID = 'slot.closeOrTab'

/** The label of the window that holds tab `viewId`, asked of the shell: this window (`own`) first, where a key's tab is. */
async function windowHolding(viewId: string, own: string): Promise<string> {
  const holds = async (window: string): Promise<boolean> => {
    try {
      return (await listTabsOf(ID, window)).tabs.some(tab => tab.id === viewId)
    } catch (e) {
      // The window closed meanwhile.
      if (isNotFound(e, 'window')) return false
      throw e
    }
  }
  if (await holds(own)) return own
  for (const label of await tagShellRejection(ID, invoke<string[]>('list_windows'))) {
    if (label !== own && (await holds(label))) return label
  }
  throw new AlreadyClosed(`[${ID}] no window holds tab ${viewId}`)
}

register({
  id: ID,
  title: () => t('slot.closeOrTab'),
  category: 'slot',
  // Right for both closes: a tab is closed only when this slot is all it holds.
  leaves: leavesSlot,
  oncePerPress: true,
  quietKeyFailures: isAlreadyClosed,
  help: {
    summary:
      "Closes that slot, or its tab when it is the tab's only slot (a pop-out window closes with its last tab). An agent in it keeps running; a plain terminal that no other slot shows is closed with it, unasked when you call this: its program ends unless a connected phone shows it. Reply = {target}: slot or tab — which close was used.",
    effect: 'write',
    args: {
      viewId: { type: 'string', description: 'Tab id (UUID) — given by tab.list.' },
      slotId: { type: 'string', description: 'Slot id (UUID) — given by slot.resolveSpatial.' },
    },
    required: ['viewId', 'slotId'],
  },
  run: async (args, context) => {
    const { viewId, slotId } = requireCoords(args, ID)
    const { layout } = await tagShellRejection(ID, invoke<ViewSnapshot>('get_view', { viewId })).catch((e: unknown) => {
      throw closedIfNotFound(e, 'view')
    })
    // The id is compared, not only the count: a slot already closed (a second press before the screen follows) must not take the tab and
    //   the slot left in it — `slot.close` then refuses.
    const slots = slotIds(layout)
    if (slots.length === 1 && slots[0] === slotId) {
      const own = readWindowLabelFromHash()
      const window = await windowHolding(viewId, own)
      // As the tab's own ✕: a person does not close a tab that another window took meanwhile.
      if (context?.human && window !== own) throw new Error(t('tab.movedAway'))
      await runTabClose({ window, view: viewId }, context)
      return { target: 'tab' }
    }
    await runSlotClose({ viewId, slotId }, context)
    return { target: 'slot' }
  },
})

registerDefaultKeybindings([{ key: 'ctrl+shift+w', area: AREA.terminal, command: ID }])
