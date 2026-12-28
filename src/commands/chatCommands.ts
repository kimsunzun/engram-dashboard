// The chat view's in-window commands: `chat.toolGroup.setExpanded` (ADR-0239), which expands · collapses a tool group, and `chat.send`
//   (ADR-0505), a key's send in the chat input, with its default rows (end of file).
// `chat.toolGroup.setExpanded`:
//   The state is owned by `store/toolGroupStore.ts`; here we only vet the arguments and route to its `setOpen` (ADR-0055 —
//   the registry is not the state authority).
//
// ★Do not attach `help` — do not put it on the bus★ (ADR-0167): expanded state is frontend state that exists separately per window. The window the bus envelope
//   goes to is chosen by the shell, so a window that does not own that slot may receive it, and that window answers a live slot with 「not found」.
//   The canonical source of the routing reason = the head comment of `renderModeCommands.ts`.

import { t } from '../i18n'
import { isToolGroupKey } from '../components/slot/chat/toolRuns'
import { AREA } from '../keymap/areas'
import { registerDefaultKeybindings } from '../keymap/rows'
import { registerWidgetCommand } from '../keymap/widgetHandlers'
import { useToolGroupStore } from '../store/toolGroupStore'
import { register } from './registry'

register({
  id: 'chat.toolGroup.setExpanded',
  title: () => t('chat.toolGroupSetExpanded'),
  category: 'chat',
  requires: ['slotId', 'groupKey', 'expanded'],
  // Arguments = `{ slotId, groupKey, expanded }` · `groupKey` = the DOM `data-tool-group` value of the group root · return value = `{ expanded }`.
  run: args => {
    const cmd = 'chat.toolGroup.setExpanded'
    const slotId = args?.slotId
    if (typeof slotId !== 'string' || slotId.length === 0) throw new Error(`[${cmd}] slotId required`)
    const groupKey = args?.groupKey
    if (typeof groupKey !== 'string' || !isToolGroupKey(groupKey)) {
      // Only the shape is checked — a mistake of passing a backend call id without the prefix is caught, but a key whose shape fits and has no group drawn (the id of a call
      //   that is not a group head, etc.) is recorded as is and answers success. Whether the key is drawn is known only by this window's render.
      throw new Error(
        `[${cmd}] groupKey must be the group's data-tool-group value (tool:… or item:…) — got: ${JSON.stringify(groupKey)}`,
      )
    }
    const expanded = args?.expanded
    if (typeof expanded !== 'boolean') {
      throw new Error(`[${cmd}] expanded must be true|false — got: ${JSON.stringify(expanded)}`)
    }
    if (!useToolGroupStore.getState().setOpen(slotId, groupKey, expanded)) {
      throw new Error(`[${cmd}] this window has no conversation view of slot '${slotId}' mounted now`)
    }
    return { expanded }
  },
})

// ADR-0505, ADR-0536: Enter in the chat input — the input box provides the handler (`RichSlot.tsx`). Only these modifier combinations, on purpose:
//   Shift+Enter is the box's own newline (a `textInput` unbind row) and any other (Ctrl+Shift+Enter …) reaches the box untouched.
// Not `oncePerPress`: a Korean IME can send Enter again after it ended a syllable, not measured whether marked as a repeat; the message would stay.
registerWidgetCommand({ id: 'chat.send', title: () => t('chat.sendCommand') })
registerDefaultKeybindings(
  ['enter', 'ctrl+enter', 'alt+enter', 'meta+enter'].map(key => ({
    key,
    area: `${AREA.chat} > ${AREA.textInput}` as const,
    command: 'chat.send',
  })),
)
