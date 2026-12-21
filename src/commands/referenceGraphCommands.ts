// `referenceGraph.show` — the LLM path that drives one Reference Graph viewer (ADR-0427). One call: resolve the target
//   through the daemon, pick the viewer, hand the request to the shell for that slot and answer where it went — nothing waits
//   on the viewer (it takes the request from the shell; `src/slots/reference-graph/showChannel.ts`).
// ★Order is the contract★: (1) resolve first — `CONFLICT` / `NOT_FOUND` are answered before any viewer opens; (2) the
//   viewer touched last if its slot still holds a graph, else the first one in window.list order (window number) → tab order
//   → tree preorder, else open one in main's active tab (the shell rechecks under its lock, so two first calls open one
//   viewer); (3) one send to the shell.
// ★Exactly one viewer changes★ — the others keep their view state (user 2026-11-27).
// ★The deadline★: an envelope's request id goes with the two shell changes (open · send) so the shell refuses them once the
//   bridge has answered `TIMEOUT`; an in-window call has no request id and no deadline (`RunContext` in `registry.ts`).
// Also here: the widget commands of a key on a focused graph node and their `referenceGraph` default rows (end of file).

import { invoke } from '@tauri-apps/api/core'

import { BusCommandError } from '../api/agentClient'
import { agentClient } from '../api/clientFactory'
import type { GraphShowRequest, GraphViewerOpened, LayoutNode, ViewSnapshot } from '../api/layoutTypes'
import { t } from '../i18n'
import { AREA } from '../keymap/areas'
import { registerDefaultKeybindings } from '../keymap/rows'
import { registerWidgetCommand } from '../keymap/widgetHandlers'
import type { WindowTabsPayload } from '../store/viewStore'
import { CommandFailure, register, type CommandArgs, type RunContext } from './registry'

const ID = 'referenceGraph.show'

/** The daemon codes passed on to the caller as they are (the bridge advertises both — `WEBVIEW_ERROR_CODES`). */
const PASSED_CODES = new Set(['CONFLICT', 'NOT_FOUND'])

export type ShowTargetWord = { agent: string } | { item: string }

export interface ShowArgs {
  target: ShowTargetWord | null
  mode: 'select' | 'focus'
  /** `''` clears the search box; `null` leaves it. */
  search: string | null
  fit: boolean
}

function word(args: CommandArgs | undefined, name: string): string | null {
  const v = args?.[name]
  if (v === undefined || v === null) return null
  if (typeof v !== 'string' || v.trim() === '') throw new Error(`[${ID}] ${name} must be a non-empty string (got: ${JSON.stringify(v)})`)
  return v.trim()
}

/** The arguments checked — throws on a wrong shape before anything is asked or opened. */
export function parseShowArgs(args?: CommandArgs): ShowArgs {
  const agent = word(args, 'agent')
  const item = word(args, 'item')
  if (agent !== null && item !== null) throw new Error(`[${ID}] give agent or item, not both`)
  const target: ShowTargetWord | null = agent !== null ? { agent } : item !== null ? { item } : null

  const rawMode = args?.mode
  let mode: ShowArgs['mode'] = 'select'
  if (rawMode !== undefined && rawMode !== null) {
    if (typeof rawMode !== 'string' || !['select', 'focus'].includes(rawMode.toLowerCase())) {
      throw new Error(`[${ID}] mode must be select or focus (got: ${JSON.stringify(rawMode)})`)
    }
    if (target === null) throw new Error(`[${ID}] mode needs agent or item`)
    mode = rawMode.toLowerCase() as ShowArgs['mode']
  }

  const rawSearch = args?.search
  if (rawSearch !== undefined && rawSearch !== null && typeof rawSearch !== 'string') {
    throw new Error(`[${ID}] search must be a string (got: ${JSON.stringify(rawSearch)})`)
  }
  const search = typeof rawSearch === 'string' ? rawSearch : null

  const rawFit = args?.fit
  if (rawFit !== undefined && rawFit !== null && typeof rawFit !== 'boolean') {
    throw new Error(`[${ID}] fit must be true or false (got: ${JSON.stringify(rawFit)})`)
  }
  const fit = rawFit === true

  if (target === null && search === null && !fit) throw new Error(`[${ID}] give agent, item, search or fit`)
  return { target, mode, search, fit }
}

/** One window's layouts as the shell answers them: its number (window.list order) and its tabs in tab-row order. */
export interface WindowLayouts {
  label: string
  number: number
  views: ViewSnapshot[]
}

export interface ViewerPlace {
  window: string
  slot: string
}

function graphSlots(node: LayoutNode, out: string[]): void {
  if (node.type === 'slot') {
    if (node.content.type === 'reference_graph') out.push(node.id)
    return
  }
  graphSlots(node.a, out)
  graphSlots(node.b, out)
}

/** Every Reference Graph slot in the fixed order: window number → tab row → tree preorder. */
export function graphSlotsInOrder(windows: WindowLayouts[]): ViewerPlace[] {
  const places: ViewerPlace[] = []
  for (const w of [...windows].sort((x, y) => x.number - y.number)) {
    for (const view of w.views) {
      const slots: string[] = []
      graphSlots(view.layout, slots)
      for (const slot of slots) places.push({ window: w.label, slot })
    }
  }
  return places
}

/** The viewer to drive: the slot touched last while it still holds a graph, else the first in the fixed order; null = none open. */
export function chooseViewer(places: ViewerPlace[], lastTouched: string | null): ViewerPlace | null {
  return places.find(p => p.slot === lastTouched) ?? places[0] ?? null
}

async function shell<T>(cmd: string, args?: Record<string, unknown>): Promise<T> {
  try {
    return await invoke<T>(cmd, args)
  } catch (e) {
    throw new Error(`[${ID}] ${e instanceof Error ? e.message : String(e)}`)
  }
}

/**
 * Every window's layouts — the main window's `viewStore` holds only its own tabs. A window whose reads fail (it closed, or a tab
 * of it closed, during the reads) is skipped; the call fails only when no window could be read.
 */
async function readLayouts(): Promise<WindowLayouts[]> {
  const labels = await shell<string[]>('list_windows')
  const reads = await Promise.allSettled(
    labels.map(async label => {
      const tabs = await shell<WindowTabsPayload>('list_tabs', { window: label })
      const views = await Promise.all(tabs.tabs.map(tab => shell<ViewSnapshot>('get_view', { viewId: tab.id })))
      return { label: tabs.label, number: tabs.number, views }
    }),
  )
  const read: WindowLayouts[] = []
  reads.forEach((r, i) => {
    if (r.status === 'fulfilled') read.push(r.value)
    else console.warn(`[${ID}] skipped window ${labels[i]} — its layout could not be read:`, r.reason)
  })
  if (read.length === 0 && reads.length > 0) {
    const first = reads.find((r): r is PromiseRejectedResult => r.status === 'rejected')
    throw first?.reason instanceof Error ? first.reason : new Error(`[${ID}] no window's layout could be read`)
  }
  return read
}

/** Step 1 — the node id the daemon resolved; its `CONFLICT` (with candidates) and `NOT_FOUND` reach the caller typed. */
async function resolveNode(target: ShowTargetWord): Promise<string> {
  let reply
  try {
    reply = await agentClient.busCommand('library.referenceGraph', 'agent' in target ? { target: target.agent } : { item: target.item })
  } catch (e) {
    if (e instanceof BusCommandError && PASSED_CODES.has(e.code)) throw new CommandFailure(e.code, e.message, e.args)
    throw e
  }
  if (typeof reply.focus !== 'string') throw new Error(`[${ID}] library.referenceGraph named no node for that target`)
  return reply.focus
}

export interface ShowReply {
  /** The window label the request was sent to. */
  window: string
  slot: string
  /** A viewer was opened for this call. */
  opened: boolean
  /** The resolved node id, null without agent or item. */
  node: string | null
}

export async function showInReferenceGraph(args: CommandArgs | undefined, context: RunContext | undefined): Promise<ShowReply> {
  const parsed = parseShowArgs(args)
  const node = parsed.target === null ? null : await resolveNode(parsed.target)
  const requestId = context?.requestId ?? null

  const [lastTouched, layouts] = await Promise.all([shell<string | null>('reference_graph_last_touched'), readLayouts()])
  let place = chooseViewer(graphSlotsInOrder(layouts), lastTouched)
  let opened = false
  if (place === null) {
    // The shell decides again under its lock: a viewer another call opened meanwhile is answered (opened = false).
    const at = await shell<GraphViewerOpened>('reference_graph_open', { requestId })
    place = { window: at.window, slot: at.slot }
    opened = at.opened
  }

  const request: GraphShowRequest = {
    target: node === null ? null : { node, mode: parsed.mode },
    search: parsed.search,
    fit: parsed.fit,
  }
  const window = await shell<string>('reference_graph_send', { requestId, slotId: place.slot, request })
  return { window, slot: place.slot, opened, node }
}

register({
  id: ID,
  title: () => t('referenceGraph.showCommand'),
  category: 'referenceGraph',
  help: {
    summary:
      "Shows a node in the Reference Graph viewer the user touched last (any window; else the first open one; none open = opens one in main's visible tab): select or focus an agent's or a library item's node, search, fit. Other viewers do not change. Reply = window · slot · opened · node — where it was sent, not the viewer's state.",
    effect: 'write',
    args: {
      agent: { type: 'string', description: "An agent (name or id) — that agent's node. Not with item." },
      item: {
        type: 'string',
        description: 'A library path, or a bare name only one item has (CONFLICT with candidates when several do) — that node. Not with agent.',
      },
      mode: {
        type: 'string',
        enum: ['select', 'focus'],
        description: 'select = highlight the node and its neighbours (default) · focus = draw only the chain through it. Needs agent or item.',
      },
      search: { type: 'string', description: "Text for the viewer's search box (empty clears it)." },
      fit: { type: 'boolean', description: 'true = fit the visible graph to the view.' },
    },
  },
  run: (args, context) => showInReferenceGraph(args, context),
})

// ADR-0505: a key on a focused graph node — the viewer provides both handlers on its node container (`ReferenceGraphSlot.tsx`); clicks stay
//   its own. Only these modifier combinations, on purpose: any other (Alt+Enter, Meta+Space …) reaches the node untouched.
registerWidgetCommand({ id: 'referenceGraph.activateNode', title: () => t('referenceGraph.activateNodeCommand') })
registerWidgetCommand({ id: 'referenceGraph.focusNode', title: () => t('referenceGraph.focusNodeCommand') })
registerDefaultKeybindings([
  ...['enter', 'ctrl+enter'].map(key => ({ key, area: AREA.referenceGraph, command: 'referenceGraph.activateNode' })),
  ...['shift+enter', 'ctrl+shift+enter', 'space', 'shift+space', 'ctrl+space'].map(key => ({
    key,
    area: AREA.referenceGraph,
    command: 'referenceGraph.focusNode',
  })),
])
