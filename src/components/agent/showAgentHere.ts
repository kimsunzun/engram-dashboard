// showAgentHere — what a finger's tap on an agent's row opens (ui-rules R43): the place that shows the agent already, else the slot "Open" of
//   the row's menu would take, else a new tab. A phone's usual tab holds only the agent tree, so "Open" alone would end at "no empty slot".

import { invoke } from '@tauri-apps/api/core'

import type { LayoutNode, ViewSnapshot } from '../../api/layoutTypes'
import { currentViewId, readWindowLabelFromHash, selectView, useViewStore } from '../../store/viewStore'
import { selectOpenTarget } from './selectOpenTarget'

function slotOf(node: LayoutNode, agentId: string): string | null {
  if (node.type === 'slot') return node.content.type === 'agent' && node.content.agent_id === agentId ? node.id : null
  return slotOf(node.a, agentId) ?? slotOf(node.b, agentId)
}

/**
 * Puts the agent into a slot this page picked by itself (`selectOpenTarget`). The pick is from the last picture of the tab: a plain terminal that took the
 * slot meanwhile keeps it, and the shell refuses, since the agent would end the program in it.
 */
// ADR-0603
export function assignToPicked(viewId: string, slotId: string, agentId: string): Promise<void> {
  // As `viewStore.assignAgent`: the slot's render mode was the previous agent's.
  useViewStore.getState().clearRenderMode(slotId)
  return invoke<void>('assign_agent', { viewId, slotId, agentId, keepTerminal: true })
}

/**
 * Shows `agentId` in this window. `false` = the window's tab is not known yet, nothing done; a refused step rejects with the shell's error, and
 * a tab made here is gone again, if nothing was put into it.
 */
export async function showAgentHere(agentId: string): Promise<boolean> {
  const label = readWindowLabelFromHash()
  const store = useViewStore.getState()
  const here = currentViewId()
  const view = selectView(store, here)
  if (!here || !view) return false

  // The tab in front first: the agent can stand in several.
  for (const viewId of [here, ...(store.windows[label]?.tabs ?? []).map(tab => tab.id).filter(id => id !== here)]) {
    const layout = selectView(store, viewId)?.layout
    const slotId = layout ? slotOf(layout, agentId) : null
    if (slotId === null) continue
    if (viewId !== here) await store.switchTab(label, viewId)
    await store.focusSlot(viewId, slotId)
    return true
  }

  const free = selectOpenTarget(view.layout, view.focusedSlotId, view.foreignSlots)
  if (free !== null) {
    await assignToPicked(here, free, agentId)
    return true
  }

  const tab = await store.createTab(label)
  try {
    // Asked for: the new tab's layout event may come after the answer of `createTab`.
    const made = await invoke<ViewSnapshot>('get_view', { viewId: tab })
    const slotId = selectOpenTarget(made.layout, made.focused_slot_id, made.foreign_slots)
    if (slotId === null) throw new Error('the new tab has no empty slot')
    await assignToPicked(tab, slotId, agentId)
  } catch (e) {
    // Back first, and only from the new tab: closing it would otherwise put its neighbour in front.
    await store.switchTabIf(label, here, tab).catch((err: unknown) => console.error('[showAgentHere] switchTabIf', err))
    // Only while it is empty: what somebody put into it meanwhile stays (ADR-0603).
    await invoke<void>('close_tab', { window: label, view: tab, onlyIfEmpty: true }).catch((err: unknown) => console.error('[showAgentHere] close_tab', err))
    throw e
  }
  return true
}
