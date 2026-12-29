// ADR-0064: slot right-click menu items are assembled only as command-id references (no direct store calls from the menu). Common ops contribute with target='*', content-specific items with target=<SlotContentType>, via registerSlotMenu.
//
// ★DOM-free★: pure Map/functions so it is unit-tested headless; DOM/Tauri dependence lives in the command handlers.

import type { SlotContent } from '../api/layoutTypes'
import { isPhone } from '../device/phone'
import { getCommand } from './registry'

export type SlotMenuTarget = SlotContent['type'] | '*'

/**
 * Execution context of the slot that opened the menu; `agentId` only for an assigned slot.
 * ★Only source of menu state (☑ · enabled)★ — the assembly site (`LayoutLeaf`) subscribes to the store and carries state here, so an open menu redraws.
 */
export interface SlotMenuCtx {
  viewId: string | null
  slotId: string
  agentId?: string | null
  content?: SlotContent
  /** This slot fills the tab (ADR-0574). */
  expanded?: boolean
  /** It is the tab's only slot. */
  alone?: boolean
  /**
   * The slot shows a terminal: whether text is selected in it, and whether a paste would reach a program now. As they were when the menu opened, not
   * followed after that. Absent = it shows none: a chat, the DOM view, any other content.
   */
  // ADR-0584
  terminal?: { selected: boolean; takesPaste: boolean }
}

/**
 * ADR-0064 fixed schema + ADR-0065 additive extension. One of two shapes:
 *   - Execution item: `commandId`, no `children`.
 *   - Container (submenu): `children` + own `id` and `title`, no `commandId`. ADR-0514: at most two submenu levels — top menu → container → container → execution items.
 * Neither or both is a dev error (fail-loud, ADR-0065 §Impact/invariants).
 */
export interface SlotMenuItem {
  /** Registry command id of an execution item (e.g. 'slot.close'); omitted for a container. Unregistered → buildSlotMenu skips + logs. */
  commandId?: string
  /** Container identity: registration key, resolved id (`container:<id>`) and last sort tie-break. ADR-0373: an id, not the title, so it is language-independent. */
  id?: string
  /** Container display name, called at build time (ADR-0373). Omitted for an execution item. */
  title?: () => string
  /** The row's text when it follows the slot's state; omitted = the command's title. Same rule as `checked` (★reads only ctx★). Not for containers. */
  label?: (ctx: SlotMenuCtx) => string
  /** Sort axis 1 — `GROUP_ORDER`. */
  group: string
  order: number
  /** ADR-0065 exclusion — hides the item in slots of the listed content types (subtraction only, not an allowlist). E.g. `['empty']` keeps the '*' registration but drops it from empty slots. */
  hideOn?: SlotContent['type'][]
  /** ADR-0065 · ADR-0514 submenu children — execution items, or containers down to the second submenu level. Present → container. */
  children?: SlotMenuItem[]
  /** False → left out, at the top level only. Same rule as `checked` (★reads only ctx★), for what the content type does not tell (`hideOn`). */
  shown?: (ctx: SlotMenuCtx) => boolean
  /**
   * Toggle ☑ (renderer = `menuitemcheckbox`); not for containers. ★Reads only ctx, never the store★ (ADR-0064) — the title is fixed at build time, so ctx is the only state carrier.
   */
  checked?: (ctx: SlotMenuCtx) => boolean
  /** False → drawn disabled. Same rule as `checked` (★reads only ctx★). Not the command's `when`, which the menu does not read. Not for containers. */
  enabled?: (ctx: SlotMenuCtx) => boolean
  /** It removes something for good: red text (ui-rules R34). Stopping an agent is not one — it can be started again. Not for containers. */
  danger?: boolean
  /** ADR-0551: it needs what only a PC's shell has, such as a second window — left out on a phone, at the top level only. */
  pcOnly?: boolean
}

/** buildSlotMenu output: items the renderer uses as is. A container (children present) is not run; its children unfold as a hover flyout. */
export interface ResolvedSlotMenuItem {
  id: string
  title: string
  run: (args?: Record<string, unknown>) => unknown
  group: string
  /** First of its group with another group before it → renderer draws a divider. */
  separatorBefore: boolean
  /** ADR-0065 resolved children of a container; undefined for an execution item. */
  children?: ResolvedSlotMenuItem[]
  label?: (ctx: SlotMenuCtx) => string
  checked?: (ctx: SlotMenuCtx) => boolean
  enabled?: (ctx: SlotMenuCtx) => boolean
  danger?: boolean
}

// ★Group render order★ (ADR-0064 §5): 'content' above 'slot-ops'. Unlisted groups sort last by name — add a new group here to fix its order.
// ADR-0584: 'clipboard' first
const GROUP_ORDER: Record<string, number> = {
  clipboard: 0,
  content: 1,
  'slot-ops': 2,
}

function groupRank(group: string): number {
  return GROUP_ORDER[group] ?? Number.POSITIVE_INFINITY
}

const contributions = new Map<SlotMenuTarget, SlotMenuItem[]>()

function itemKey(item: SlotMenuItem): string {
  return item.commandId ?? `container:${item.id ?? ''}`
}

/**
 * Register a slot menu contribution. Re-contributing the same (target, key) warns and replaces (last wins; reveals HMR re-evaluation, duplicate loads, typos).
 * key = commandId, or 'container:'+id for a container.
 */
export function registerSlotMenu(target: SlotMenuTarget, items: SlotMenuItem[]): void {
  const list = contributions.get(target) ?? []
  for (const item of items) {
    const key = itemKey(item)
    const idx = list.findIndex(existing => itemKey(existing) === key)
    if (idx >= 0) {
      console.warn(`[slotMenu] duplicate contribution re-registered — replaced: target='${target}' key='${key}'`)
      list[idx] = item
    } else {
      list.push(item)
    }
  }
  contributions.set(target, list)
}

function compareItems(a: SlotMenuItem, b: SlotMenuItem): number {
  const gr = groupRank(a.group) - groupRank(b.group)
  if (gr !== 0) return gr
  if (a.group !== b.group) return a.group < b.group ? -1 : 1
  if (a.order !== b.order) return a.order - b.order
  const ka = itemKey(a)
  const kb = itemKey(b)
  return ka < kb ? -1 : ka > kb ? 1 : 0
}

/**
 * Null (skip) when unresolvable. ★fail-loud but crash-free (FIX-1)★: runs at right-click render time, so a throw would blank the app — console.error and skip the item.
 */
function resolveRunnable(commandId: string, target: SlotContent['type']): ResolvedSlotMenuItem | null {
  const cmd = getCommand(commandId)
  if (!cmd) {
    console.error(`[slotMenu] unregistered commandId "${commandId}" (target=${target}) — skipped`)
    return null
  }
  return { id: cmd.id, title: cmd.title(), run: cmd.run, group: '', separatorBefore: false }
}

/** `entry` with what the contribution says about how its row is drawn. */
function withRowState(entry: ResolvedSlotMenuItem, item: SlotMenuItem): ResolvedSlotMenuItem {
  return {
    ...entry,
    ...(item.label ? { label: item.label } : {}),
    ...(item.checked ? { checked: item.checked } : {}),
    ...(item.enabled ? { enabled: item.enabled } : {}),
    ...(item.danger ? { danger: true } : {}),
  }
}

// ADR-0514: top menu → container → container → execution items; a container deeper than this is a dev error.
const MAX_SUBMENU_DEPTH = 2

/** The one container test — the shape check, resolve and the boot check all use it, so an empty `children` never makes a container. */
function hasChildren(item: SlotMenuItem): item is SlotMenuItem & { children: SlotMenuItem[] } {
  return Array.isArray(item.children) && item.children.length > 0
}

/**
 * ADR-0065 §Impact/invariants shape check: execution item (commandId, no children) XOR container (non-empty children + id + title, no commandId). Violation → console.error, return false (skip).
 * `depth` = how many containers enclose the item (0 = top menu); a container at depth MAX_SUBMENU_DEPTH would open a third submenu level and is forbidden.
 */
function validateItemShape(item: SlotMenuItem, target: SlotMenuTarget, depth: number): boolean {
  const hasCmd = typeof item.commandId === 'string' && item.commandId.length > 0
  const isContainer = hasChildren(item)
  const label = item.commandId ?? item.id ?? '(untitled)'
  if (hasCmd && isContainer) {
    console.error(`[slotMenu] item "${label}" (target=${target}) — cannot have both commandId and children (execution item XOR container) — skipped`)
    return false
  }
  if (!hasCmd && !isContainer) {
    console.error(`[slotMenu] item "${label}" (target=${target}) — has neither commandId nor children (execution item XOR container required) — skipped`)
    return false
  }
  if (isContainer) {
    if (depth >= MAX_SUBMENU_DEPTH) {
      console.error(`[slotMenu] item "${label}" (target=${target}) — nesting deeper than ${MAX_SUBMENU_DEPTH} submenu levels not allowed — skipped`)
      return false
    }
    if (typeof item.id !== 'string' || item.id.length === 0) {
      console.error(`[slotMenu] container "${label}" (target=${target}) — a container needs an id — skipped`)
      return false
    }
    if (typeof item.title !== 'function') {
      console.error(`[slotMenu] container "${label}" (target=${target}) — a container needs a title function — skipped`)
      return false
    }
    for (const field of ['label', 'checked', 'enabled', 'danger'] as const) {
      if (item[field]) {
        console.error(`[slotMenu] container "${label}" (target=${target}) — a container cannot have ${field} — skipped`)
        return false
      }
    }
  }
  return true
}

/**
 * A container's resolved children, declaration order kept (ADR-0065 — no re-sorting, unlike the top level). `depth` = how many containers enclose them.
 * ★Empty container omitted (FIX-1)★: if all children are skipped it would be a dead leaf, so console.error + return null (the caller skips it).
 */
function resolveContainer(item: SlotMenuItem, contentType: SlotContent['type'], depth: number): ResolvedSlotMenuItem | null {
  const children: ResolvedSlotMenuItem[] = []
  for (const child of item.children ?? []) {
    if (child.hideOn?.includes(contentType) ?? false) continue
    if (!validateItemShape(child, contentType, depth)) continue
    if (hasChildren(child)) {
      const nested = resolveContainer(child, contentType, depth + 1)
      if (nested) children.push(nested)
    } else {
      const rc = resolveRunnable(child.commandId as string, contentType)
      if (rc) children.push(withRowState(rc, child))
    }
  }
  if (children.length === 0) {
    console.error(`[slotMenu] container "${item.id}" (target=${contentType}) — all children were skipped, leaving an empty container — omitted`)
    return null
  }
  return {
    // ADR-0373: id comes from the container's own id so the React key · data-attr survive a language switch. run is a no-op.
    id: `container:${item.id}`,
    title: (item.title as () => string)(),
    run: () => undefined,
    group: '',
    separatorBefore: false,
    children,
  }
}

/** A verdict that throws leaves the item out: it runs while the menu is drawn, as `resolveRunnable` does. */
function isShown(item: SlotMenuItem, ctx: SlotMenuCtx | undefined): boolean {
  if (!item.shown) return true
  if (!ctx) return false
  try {
    return item.shown(ctx)
  } catch (err) {
    console.error(`[slotMenu] shown verdict failed — leaving "${itemKey(item)}" out:`, err)
    return false
  }
}

/**
 * Contributions for contentType ∪ '*', sorted, resolved against the registry.
 * ★Order is independent of registration order★ (ADR-0064): (GROUP_ORDER rank, order), ties by key — no wobble from import/HMR order.
 * ★hideOn (ADR-0065)★: removed first (subtraction; '*' universality kept). Applies at every submenu level (FIX-2).
 * ★Submenus (ADR-0065 · ADR-0514)★: up to two levels; a container deeper than that is a dev error + skip.
 * ★dedupe (FIX-2)★: same key from '*' and contentType → keep the first in final order (defensive; content sorts before slot-ops).
 * ★fail-loud but crash-free (FIX-1)★: unregistered commandId or shape violation → console.error + skip, never throw.
 * separatorBefore: true on the first item of each new group (not the very first).
 * `ctx` = the open menu's; without it an item that needs it to say whether it is `shown` is left out.
 */
export function buildSlotMenu(contentType: SlotContent['type'], ctx?: SlotMenuCtx): ResolvedSlotMenuItem[] {
  const merged: SlotMenuItem[] = [...(contributions.get('*') ?? []), ...(contributions.get(contentType) ?? [])]

  const phone = isPhone()
  const visible = merged.filter(item => !(item.hideOn?.includes(contentType) ?? false) && !(phone && item.pcOnly) && isShown(item, ctx))

  const sorted = visible.slice().sort(compareItems)

  const resolved: ResolvedSlotMenuItem[] = []
  const seen = new Set<string>()
  let prevGroup: string | null = null
  for (const item of sorted) {
    // ★A skip does not update seen · prevGroup★ — so the divider calculation follows the actual render order.
    const key = itemKey(item)
    if (seen.has(key)) continue
    if (!validateItemShape(item, contentType, 0)) continue

    const rr = hasChildren(item) ? resolveContainer(item, contentType, 1) : resolveRunnable(item.commandId as string, contentType)
    if (!rr) continue
    const entry = withRowState(
      { ...rr, group: item.group, separatorBefore: prevGroup !== null && prevGroup !== item.group },
      item,
    )
    seen.add(key)
    resolved.push(entry)
    prevGroup = item.group
  }
  return resolved
}

function validateContribution(item: SlotMenuItem, target: SlotMenuTarget, depth: number): void {
  // FIX-3: on violation the commandId validation below is meaningless, so skip.
  if (!validateItemShape(item, target, depth)) return
  if (hasChildren(item)) {
    for (const child of item.children) validateContribution(child, target, depth + 1)
  } else if (item.commandId && !getCommand(item.commandId)) {
    console.error(`[slotMenu] unregistered commandId "${item.commandId}" (target=${target}) — contribution will be skipped at render`)
  }
}

/**
 * Boot-time validation of every registered contribution (no right click needed): (1) shape, recursively into children (FIX-3); (2) commandId exists in the registry for execution items at every level (FIX-1).
 * console.error only, never throw. ★No sorting/resolve/hideOn★ — pure validation.
 */
export function validateSlotMenuContributions(): void {
  for (const [target, items] of contributions) {
    for (const item of items) validateContribution(item, target, 0)
  }
}

/** Test only — resets contributions between tests; never call from production code. */
export function __resetSlotMenuForTest(): void {
  contributions.clear()
}
