// `slot.focusNext` and `slot.focusPrevious` — F6 and Shift+F6: the keyboard focus goes to the next or previous slot of the shown tab.
// ★They move the DOM focus, and the shell's focused slot only for a content slot★, as a click does: while the keys are in a control slot (the
//   agent tree, settings, usage, a library) the focused slot stays the last content slot — the one "Open" and the slot commands act on, which the ring marks (ADR-0588).
// ADR-0571

import { arriveAt, slotOnItsWay } from '../components/layout/ShownTabFocus'
import { slotFrame } from '../components/preset/draftClose'
import { modalOpen } from '../components/ui/modalStack'
import { ownerSlotOf } from '../components/ui/ownerSlot'
import { t } from '../i18n'
import { AREA, CONTENT_SLOT_ATTR } from '../keymap/areas'
import { registerDefaultKeybindings } from '../keymap/rows'
import { currentViewId, selectView, useViewStore } from '../store/viewStore'
import { register } from './registry'

/** Goes one slot along the screen order, wrapping. `false` = the focus stays where it is: no other slot, or a dialog keeps it. */
async function focusSlotAlong(step: 1 | -1): Promise<boolean> {
  const viewId = currentViewId()
  const view = selectView(useViewStore.getState(), viewId)
  if (viewId === null || view === null || view.screenOrder.length < 2 || modalOpen()) return false
  const order = view.screenOrder
  // The press before this one, or a choice in the monitoring picker, may not have arrived yet. With the focus in no slot of this tab, the shell's focused slot is where a slot key acts (ADR-0505 decision 1).
  const from = [slotOnItsWay(), ownerSlotOf(document.activeElement), view.focusedSlotId].find(id => id !== null && order.includes(id))
  const at = order.findIndex(id => id === from)
  // No slot to start from: the first one, or the last one backwards.
  const slotId = order[at === -1 && step === -1 ? order.length - 1 : (at + step + order.length) % order.length]
  const frame = slotFrame(slotId)
  if (frame === null) return false
  const { focusSlot, collapseSlot } = useViewStore.getState()
  // ADR-0574: another slot may fill the tab, also before this window knows it. The focus write ends that; a control slot gets none.
  await arriveAt(viewId, slotId, () => (frame.hasAttribute(CONTENT_SLOT_ATTR) ? focusSlot(viewId, slotId) : collapseSlot(viewId)))
  return true
}

function registerSlotStep(id: string, title: () => string, step: 1 | -1, summary: string): void {
  register({
    id,
    title,
    category: 'slot',
    help: { summary, effect: 'write' },
    run: async () => ({ moved: await focusSlotAlong(step) }),
  })
}

registerSlotStep(
  'slot.focusNext',
  () => t('slot.focusNext'),
  1,
  "Moves the keyboard focus to the next slot of the visible tab, in screen order (from the top down) and around at the end, in the dashboard window the call reaches. While one slot fills the tab, all are shown again. A slot with an agent or a plain terminal and an empty one also become the focused slot. Reply = {moved}: false when the tab has no other slot or a dialog is open there (nothing changed).",
)
registerSlotStep(
  'slot.focusPrevious',
  () => t('slot.focusPrevious'),
  -1,
  'As slot.focusNext, to the previous slot.',
)

// F6 / Shift+F6 = Visual Studio "Next split pane", VS Code "Focus Next Part", Edge "Move focus to next pane". Also from a terminal, whose program does not get
//   them: VS Code keeps F6 there, and with it a person who came into a terminal can leave it.
registerDefaultKeybindings([
  { key: 'f6', area: AREA.global, command: 'slot.focusNext' },
  { key: 'shift+f6', area: AREA.global, command: 'slot.focusPrevious' },
])
