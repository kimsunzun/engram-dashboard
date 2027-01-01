// ★Control-slot focus excluded★: the tree (agent_list) and usage (usage) slots are not "work slots" and are not focus targets (LayoutLeaf's click-to-focus gate no longer focuses them). Even in existing/edge backend states (a control slot already focused, or focus=null) this function guards so "open" never overwrites a control slot with an agent terminal.

import type { LayoutNode, SlotContent } from '../../api/layoutTypes'

/**
 * ★Allowlist★: a slot that is work and not a control — a click focuses it, it has the ring, a key command takes it, it can fill its tab. A new control variant (ADR-0060) is none of that unless it is named here. The shell's twin = `SlotContent::is_content_slot` (`src-tauri/src/layout/types.rs`).
 * ★Not whether an agent may take its place★ — {@link agentMayReplace}.
 */
export function isContentSlot(content: SlotContent): boolean {
  return agentMayReplace(content) || content.type === 'terminal'
}

/** Whether an agent opened from the tree may take the place of this content when its slot has the focus. A terminal is not one: it would end the program in it. */
// ADR-0603
function agentMayReplace(content: SlotContent): boolean {
  return content.type === 'empty' || content.type === 'agent'
}

function findSlotById(node: LayoutNode, slotId: string): Extract<LayoutNode, { type: 'slot' }> | null {
  if (node.type === 'slot') return node.id === slotId ? node : null
  return findSlotById(node.a, slotId) ?? findSlotById(node.b, slotId)
}

// The same answer as the shell `ViewManager::slot_is_free` — an unknown content slot is occupied even if carried as `empty` (TRD S21-storage §6-2).
// ADR-0059
// ADR-0280
function firstEmptySlotId(node: LayoutNode, foreign: ReadonlySet<string>): string | null {
  if (node.type === 'slot') return node.content.type === 'empty' && !foreign.has(node.id) ? node.id : null
  return firstEmptySlotId(node.a, foreign) ?? firstEmptySlotId(node.b, foreign)
}

/**
 * `foreignSlots` = the cache's `foreignSlots`. Auto-selection (open) never picks such a slot even if focused — the original disappears only when content is explicitly placed, the slot is closed, or its tab is closed (TRD S21-storage §6-2).
 */
export function selectOpenTarget(
  layout: LayoutNode,
  focusedSlotId: string | null,
  foreignSlots: readonly string[],
): string | null {
  const foreign = new Set(foreignSlots)
  if (focusedSlotId != null && !foreign.has(focusedSlotId)) {
    const focused = findSlotById(layout, focusedSlotId)
    if (focused != null && agentMayReplace(focused.content)) return focused.id
  }
  return firstEmptySlotId(layout, foreign)
}
