// ★Role★: human click, palette, keybinding and LLM all pass through the same command and id (§5 single control surface, ADR-0055); the menu never calls the store directly (ADR-0064 invariant).
// ★One menu component★ (ADR-0064 §5): content (AgentList, etc.) no longer owns its own pane menu. It draws through the shared `ContextMenu`
//   (focus, Esc, submenus) and turns the registry items into its rows: each row runs its command id with the slot's bag (`fireAndForget`) and
//   shows the key that would run that command in the slot the menu was opened on (ADR-0535).

import { useRef } from 'react'

import type { KeybindingsClient } from '../../api/keybindingsClient'
import { fireAndForget } from '../../commands/dispatch'
import type { CommandArgs } from '../../commands/registry'
import type { ResolvedSlotMenuItem, SlotMenuCtx } from '../../commands/slotMenu'
import { innermostAreaElement, SLOT_FRAME_SELECTOR } from '../../keymap/areas'
import { useKeyLabels, usePlaceChain, type PlaceTarget } from '../../keymap/labels'
import ContextMenu, { type ContextMenuItem, type ContextMenuPlace } from '../ui/ContextMenu'

type SlotContextMenuProps = ContextMenuPlace & {
  /** Items already sorted by group·order and registry-resolved (buildSlotMenu output). */
  items: ResolvedSlotMenuItem[]
  ctx: SlotMenuCtx
  onClose: () => void
  /** The keybindings whose keys the items show — a test plugs in a fake here (ADR-0012); production uses the window's client. */
  keybindings?: KeybindingsClient
}

/** The leaf's border element (`LayoutLeaf.tsx` `data-slot-border`) — it holds the slot's content and then this menu. */
function slotBorderOf(menu: Element): Element | null {
  return menu.closest('[data-slot-border]')
}

/**
 * The place whose keys the items show (R12): the slot content's innermost keyboard area (a terminal's `.xterm`, the graph canvas, a
 * chat root, the agent tree, a preset editor, else the library screen around it), else the content root (the border's first child),
 * else the slot's frame.
 */
function slotPlaceOf(menu: Element): Element | null {
  const first = slotBorderOf(menu)?.firstElementChild
  const content = first && first !== menu ? first : null
  return (content && innermostAreaElement(content)) ?? content ?? menu.closest(SLOT_FRAME_SELECTOR)
}

/** The slot (and its agent) the menu was opened on — a key acts on it only with these values, from the row or the slot's chain. */
function slotTarget(ctx: SlotMenuCtx): PlaceTarget {
  return {
    slotId: { value: ctx.slotId },
    ...(ctx.viewId ? { viewId: { value: ctx.viewId } } : {}),
    ...(ctx.agentId ? { agentId: { value: ctx.agentId } } : {}),
  }
}

// ★The execution bag = slot coordinates + slot content only★ — pick fields so that fields added to ctx for menu-state verdicts are not passed on. The caller's identity is not carried either: `__engramCmd` can build the same bag, so the argument value cannot be the caller verdict (`registry.ts` `humanOnly` doc — the closing axis is the caller).
function commandArgs(ctx: SlotMenuCtx): CommandArgs {
  return { viewId: ctx.viewId, slotId: ctx.slotId, agentId: ctx.agentId, content: ctx.content }
}

// ★Called during render, so a throw must not escape★ (fail-loud but crash-free, as slotMenu FIX-1) — without an error boundary one contribution's throw blanks the screen. Verdict failure = off · disabled.
function evaluate(item: ResolvedSlotMenuItem, what: 'checked' | 'enabled' | 'shown', fn: () => boolean): boolean {
  try {
    return fn()
  } catch (err) {
    console.error(`[SlotContextMenu] ${what} verdict failed — drawing "${item.id}" as ${{ checked: 'off', enabled: 'disabled', shown: 'absent' }[what]}:`, err)
    return false
  }
}

/** The rows there are in this slot now: a submenu whose rows are all absent is absent too. */
function rowsIn(items: ResolvedSlotMenuItem[], ctx: SlotMenuCtx): ResolvedSlotMenuItem[] {
  return items.flatMap(item => {
    const { shown, children } = item
    if (shown && !evaluate(item, 'shown', () => shown(ctx))) return []
    if (!children || children.length === 0) return [item]
    const rows = rowsIn(children, ctx)
    return rows.length === 0 ? [] : [{ ...item, children: rows }]
  })
}

// ADR-0064/0055: a row runs through the palette/keybinding/LLM helper — the sync throw, async reject and thenable-swallow safety net is not re-implemented. Submenu children run the same way (§5 — a submenu is presentation only).
function toRow(item: ResolvedSlotMenuItem, ctx: SlotMenuCtx, keyOf: (id: string) => string | null): ContextMenuItem {
  const checkedFn = item.checked
  const enabledFn = item.enabled
  const row: ContextMenuItem = {
    id: item.id,
    label: item.label?.(ctx) ?? item.title,
    separatorBefore: item.separatorBefore,
    ...(checkedFn ? { checked: evaluate(item, 'checked', () => checkedFn(ctx)) } : {}),
    ...(enabledFn && !evaluate(item, 'enabled', () => enabledFn(ctx)) ? { disabled: true } : {}),
    ...(item.danger ? { danger: true } : {}),
  }
  if (item.children && item.children.length > 0) return { ...row, children: item.children.map(child => toRow(child, ctx, keyOf)) }
  return { ...row, keyLabel: keyOf(item.id) ?? undefined, onSelect: () => fireAndForget(item.id, commandArgs(ctx)) }
}

export default function SlotContextMenu({ items, ctx, onClose, keybindings, ...place }: SlotContextMenuProps) {
  const ref = useRef<HTMLDivElement>(null)
  // R12: a keybindings change redraws the open menu too (it subscribes as any reader does).
  const labels = useKeyLabels(keybindings)
  // The content can be replaced under the open menu (LayoutLeaf swaps it), so the place is read again when the border's tree changes.
  const chain = usePlaceChain(ref, slotPlaceOf, slotBorderOf)
  const target = slotTarget(ctx)
  return (
    <ContextMenu
      {...place}
      items={rowsIn(items, ctx).map(item => toRow(item, ctx, id => labels(id, chain, target)))}
      onClose={onClose}
      markerPrefix="slot-menu"
      menuRef={ref}
      // ADR-0429: a popup opened from a slot renders in the window's top layer, never inside the slot's DOM. This menu predates the rule and
      //   stays in the slot until its audit (T-280) — do not copy `portal={false}`.
      portal={false}
    />
  )
}
