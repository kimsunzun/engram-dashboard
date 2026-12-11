// ★Role★: human click, palette, keybinding and LLM all pass through the same command and id (§5 single control surface, ADR-0055); the menu never calls the store directly (ADR-0064 invariant).
// ★One menu component★ (ADR-0064 §5): content (AgentList, etc.) no longer owns its own pane menu. It draws through the shared `ContextMenu`
//   and turns the registry items into its rows: each row runs its command id with the slot's bag (`fireAndForget`).

import { fireAndForget } from '../../commands/dispatch'
import type { CommandArgs } from '../../commands/registry'
import type { ResolvedSlotMenuItem, SlotMenuCtx } from '../../commands/slotMenu'
import ContextMenu, { type ContextMenuItem } from '../ui/ContextMenu'

interface SlotContextMenuProps {
  x: number
  y: number
  /** Items already sorted by group·order and registry-resolved (buildSlotMenu output). */
  items: ResolvedSlotMenuItem[]
  ctx: SlotMenuCtx
  onClose: () => void
}

// ★The execution bag = slot coordinates + slot content only★ — pick fields so that fields added to ctx for menu-state verdicts are not passed on. The caller's identity is not carried either: `__engramCmd` can build the same bag, so the argument value cannot be the caller verdict (`registry.ts` `humanOnly` doc — the closing axis is the caller).
function commandArgs(ctx: SlotMenuCtx): CommandArgs {
  return { viewId: ctx.viewId, slotId: ctx.slotId, agentId: ctx.agentId, content: ctx.content }
}

// ★Called during render, so a throw must not escape★ (fail-loud but crash-free, as slotMenu FIX-1) — without an error boundary one contribution's throw blanks the screen. Verdict failure = off · disabled.
function evaluate(item: ResolvedSlotMenuItem, what: 'checked' | 'enabled', fn: () => boolean): boolean {
  try {
    return fn()
  } catch (err) {
    console.error(`[SlotContextMenu] ${what} verdict failed — drawing "${item.id}" as ${what === 'checked' ? 'off' : 'disabled'}:`, err)
    return false
  }
}

// ADR-0064/0055: a row runs through the palette/keybinding/LLM helper — the sync throw, async reject and thenable-swallow safety net is not re-implemented. Submenu children run the same way (§5 — a submenu is presentation only).
function toRow(item: ResolvedSlotMenuItem, ctx: SlotMenuCtx): ContextMenuItem {
  const checkedFn = item.checked
  const enabledFn = item.enabled
  return {
    id: item.id,
    label: item.title,
    separatorBefore: item.separatorBefore,
    ...(checkedFn ? { checked: evaluate(item, 'checked', () => checkedFn(ctx)) } : {}),
    ...(enabledFn && !evaluate(item, 'enabled', () => enabledFn(ctx)) ? { disabled: true } : {}),
    ...(item.children && item.children.length > 0
      ? { children: item.children.map(child => toRow(child, ctx)) }
      : { onSelect: () => fireAndForget(item.id, commandArgs(ctx)) }),
  }
}

export default function SlotContextMenu({ x, y, items, ctx, onClose }: SlotContextMenuProps) {
  return (
    <ContextMenu
      x={x}
      y={y}
      items={items.map(item => toRow(item, ctx))}
      onClose={onClose}
      markerPrefix="slot-menu"
      // Predates ADR-0429 and keeps its place inside the slot until it is audited (`docs/reference/architecture.md` frontend rules).
      portal={false}
    />
  )
}
