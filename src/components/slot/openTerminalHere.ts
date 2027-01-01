// A person opens a plain terminal in an empty slot, from the menu or from the picker of open ones: the shell places it, and the keyboard focus goes into it
//   (`slotFocusRequestStore.ts`).
// ADR-0603 · ADR-0577

import type { ShellKind, TerminalInfo } from '../../api/types'
import { useSlotFocusRequest } from '../../store/slotFocusRequestStore'
import { useViewStore } from '../../store/viewStore'

export async function openTerminalHere(viewId: string, slotId: string, what: { shell: ShellKind } | { terminalId: string }): Promise<TerminalInfo> {
  const { slotGenerations, openTerminal } = useViewStore.getState()
  const generation = slotGenerations[slotId] ?? 0
  const from = document.activeElement
  const terminal = await openTerminal(viewId, slotId, what)
  useSlotFocusRequest.getState().ask({ viewId, slotId, terminalId: terminal.id, generation, from })
  return terminal
}
