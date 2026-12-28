// `slot.focusNext` and `slot.focusPrevious` — F6 and Shift+F6: the keyboard focus goes to the next or previous slot of the shown tab.
// ★They move the DOM focus, and the shell's focused slot only for a content slot★, as a click does: while the keys are in a control slot (the
//   agent tree, settings, usage, a library) the ring stays on the last content slot — it says which slot "Open" and the slot commands act on.
// ADR-0571

import { enterSlot } from '../components/layout/ShownTabFocus'
import { slotFrame } from '../components/preset/draftClose'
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
  if (viewId === null || view === null || view.screenOrder.length < 2) return false
  const order = view.screenOrder
  // With the focus in no slot of this tab, the shell's focused slot is where a slot key acts (ADR-0505 decision 1).
  const held = ownerSlotOf(document.activeElement)
  const at = order.indexOf(held !== null && order.includes(held) ? held : (view.focusedSlotId ?? ''))
  // No slot to start from: the first one, or the last one backwards.
  const slotId = order[at === -1 && step === -1 ? order.length - 1 : (at + step + order.length) % order.length]
  const frame = slotFrame(slotId)
  if (frame === null || !enterSlot(frame)) return false
  if (frame.hasAttribute(CONTENT_SLOT_ATTR)) await useViewStore.getState().focusSlot(viewId, slotId)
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
  "Moves the keyboard focus to the next slot of the visible tab, in screen order (from the top down) and around at the end, in the dashboard window the call reaches. A slot with an agent and an empty one also become the focused slot. Reply = {moved}: false when the tab has no other slot or a dialog is open there (nothing changed).",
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
