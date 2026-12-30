// `referenceGraph.show` — drives one Reference Graph viewer, for an LLM and for a person's "Show in reference graph" (ADR-0427). One call: resolve the
//   target through the daemon, hand the request to the shell and answer where it went — nothing waits on the viewer (it takes the request
//   from the shell; `src/slots/reference-graph/showChannel.ts`).
// ★Order is the contract★: (1) resolve first — `CONFLICT` / `NOT_FOUND` are answered before any viewer opens; (2) one call to the shell, which
//   chooses the viewer and stores the request under one lock. On a PC a person gets the graph window and an LLM the viewer touched last, else
//   the first graph slot, else the window (`src-tauri/src/reference_graph_window.rs`); on a phone a graph slot (ADR-0591).
// ★Exactly one viewer changes★ — the others keep their view state (user 2026-11-27).
// ★The deadline★: an envelope's request id goes with the call so the shell refuses it once the
//   bridge has answered `TIMEOUT`; an in-window call has no request id and no deadline (`RunContext` in `registry.ts`).
// Also here: the widget commands of a key on a focused graph node and their `referenceGraph` default rows (end of file).

import { invoke } from '@tauri-apps/api/core'

import { BusCommandError } from '../api/agentClient'
import { agentClient } from '../api/clientFactory'
import { runLibraryScreenCommand } from '../api/libraryScreenCommand'
import type { GraphShown, GraphShowRequest } from '../api/layoutTypes'
import { t } from '../i18n'
import { AREA } from '../keymap/areas'
import { registerDefaultKeybindings } from '../keymap/rows'
import { registerWidgetCommand } from '../keymap/widgetHandlers'
import { quoteArg } from './args'
import { CommandFailure, register, runAsHuman, type CommandArgs, type RunContext } from './registry'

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
  /** `'window'` = the graph window, whatever was touched last. */
  viewer: 'window' | null
}

function word(args: CommandArgs | undefined, name: string): string | null {
  const v = args?.[name]
  if (v === undefined || v === null) return null
  if (typeof v !== 'string' || v.trim() === '') throw new Error(`[${ID}] ${name} must be a non-empty string (got: ${quoteArg(v)})`)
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
      throw new Error(`[${ID}] mode must be select or focus (got: ${quoteArg(rawMode)})`)
    }
    if (target === null) throw new Error(`[${ID}] mode needs agent or item`)
    mode = rawMode.toLowerCase() as ShowArgs['mode']
  }

  const rawSearch = args?.search
  if (rawSearch !== undefined && rawSearch !== null && typeof rawSearch !== 'string') {
    throw new Error(`[${ID}] search must be a string (got: ${quoteArg(rawSearch)})`)
  }
  const search = typeof rawSearch === 'string' ? rawSearch : null

  const rawFit = args?.fit
  if (rawFit !== undefined && rawFit !== null && typeof rawFit !== 'boolean') {
    throw new Error(`[${ID}] fit must be true or false (got: ${quoteArg(rawFit)})`)
  }
  const fit = rawFit === true

  const rawViewer = word(args, 'viewer')
  if (rawViewer !== null && rawViewer.toLowerCase() !== 'window') {
    throw new Error(`[${ID}] viewer must be window (got: ${quoteArg(rawViewer)})`)
  }
  const viewer = rawViewer === null ? null : 'window'

  if (target === null && search === null && !fit) throw new Error(`[${ID}] give agent, item, search or fit`)
  return { target, mode, search, fit, viewer }
}

/**
 * The `reason` of a phone's `CONFLICT` when the visible tab has no empty area for a new viewer
 * (`NO_EMPTY_SLOT_REASON` in `src-tauri/src/layout/apply/show.rs` — the two strings are a pair).
 */
// ADR-0503 d7 · ADR-0059
const NO_EMPTY_SLOT = 'no-empty-slot'

/**
 * One shell invoke. A refusal comes as `{code, message, args?}`, a call that never reached the command as a string; only the no-empty-area
 * `CONFLICT` stays typed (`CommandFailure`, the shell's text as is — the LLM reads it, the screen words it with
 * `graphFailureText`), anything else is a plain error (`INTERNAL` at the bridge).
 */
async function shell<T>(cmd: string, args?: Record<string, unknown>): Promise<T> {
  try {
    return await invoke<T>(cmd, args)
  } catch (e) {
    if (e !== null && typeof e === 'object' && 'message' in e && typeof e.message === 'string') {
      const refusal = e as { code?: unknown; message: string; args?: { reason?: unknown } | null }
      if (refusal.code === 'CONFLICT' && refusal.args?.reason === NO_EMPTY_SLOT) {
        throw new CommandFailure('CONFLICT', refusal.message, { reason: NO_EMPTY_SLOT })
      }
      throw new Error(`[${ID}] ${refusal.message}`)
    }
    throw new Error(`[${ID}] ${String(e)}`)
  }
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
  /** null = the graph window. */
  slot: string | null
  /** A viewer was opened for this call. */
  opened: boolean
  /** The resolved node id, null without agent or item. */
  node: string | null
}

/** The registered command's body (`referenceGraph.show`) — the screens go through `showInReferenceGraph` below. */
export async function runShowCommand(args: CommandArgs | undefined, context: RunContext | undefined): Promise<ShowReply> {
  const parsed = parseShowArgs(args)
  const node = parsed.target === null ? null : await resolveNode(parsed.target)
  const request: GraphShowRequest = {
    target: node === null ? null : { node, mode: parsed.mode },
    search: parsed.search,
    fit: parsed.fit,
  }
  // A missing request id proves no person: an `__engramCmd` call has none either.
  const { window, slot, opened } = await shell<GraphShown>('reference_graph_show', {
    requestId: context?.requestId ?? null,
    request,
    human: context?.human === true,
    viewer: parsed.viewer,
  })
  return { window, slot, opened, node }
}

register({
  id: ID,
  title: () => t('referenceGraph.showCommand'),
  category: 'referenceGraph',
  help: {
    summary:
      "Shows a node in the Reference Graph viewer the user touched last (an area or the graph window; else the first graph area; none = the graph window, which opens over the middle of main without taking the foreground — one already open is not brought forward): select or focus an agent's or a library item's node, search, fit. Other viewers do not change. Reply = window · slot (null = the graph window; window.close closes it) · opened · node — where it was sent, not the viewer's state.",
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
      viewer: { type: 'string', enum: ['window'], description: 'window = the graph window, whatever was touched last.' },
    },
  },
  run: (args, context) => runShowCommand(args, context),
})

// ADR-0505: a key on a focused graph node — the viewer provides both handlers on its node container (`ReferenceGraphSlot.tsx`); clicks stay
//   its own. Only these modifier combinations, on purpose: any other (Alt+Enter, Meta+Space …) reaches the node untouched. Ctrl+Shift+Enter is
//   the app's everywhere (ADR-0574, `slotExpandCommands.ts`).
registerWidgetCommand({ id: 'referenceGraph.activateNode', title: () => t('referenceGraph.activateNodeCommand') })
registerWidgetCommand({ id: 'referenceGraph.focusNode', title: () => t('referenceGraph.focusNodeCommand') })
/** The default keys of the two — where no keymap runs, the viewer answers these itself (`ReferenceGraphSlot.tsx`, ADR-0591). */
export const GRAPH_NODE_KEYS = {
  activate: ['enter', 'ctrl+enter'],
  focus: ['shift+enter', 'space', 'shift+space', 'ctrl+space'],
}
registerDefaultKeybindings([
  ...GRAPH_NODE_KEYS.activate.map(key => ({ key, area: AREA.referenceGraph, command: 'referenceGraph.activateNode' })),
  ...GRAPH_NODE_KEYS.focus.map(key => ({ key, area: AREA.referenceGraph, command: 'referenceGraph.focusNode' })),
])

/**
 * Every screen's "Show in reference graph" (PRD OD6): the library detail pane's Graph button, the library list and tree menus, the
 * preset editors' Graph button and the agent tree row menu. It runs the command the LLM calls (`referenceGraph.show {agent}` / `{item}`) on the
 * human path (`runAsHuman`), which makes the shell bring the graph window forward with the focus (ADR-0591).
 * A phone answers a slot; the find-and-focus then brings exactly that one forward (`slot.focusLast {kind: ReferenceGraph, slot_id}`, ADR-0493).
 * ★Neither moves the focus on the LLM path★ (the registry's `run`, ADR-0302).
 * Rejects with the failing step's error (`CONFLICT` / `NOT_FOUND` as `CommandFailure`), or `NOT_FOUND` reason `viewer-closed` when a phone's slot
 * is gone before it comes forward (the request was queued but nothing came forward — the person who pressed waits for a line, failure-reporting
 * rule a); the caller words it with `graphFailureText`.
 */
export async function showInReferenceGraph(target: ShowTargetWord): Promise<void> {
  const reply = (await runAsHuman(ID, 'agent' in target ? { agent: target.agent } : { item: target.item })) as Partial<ShowReply> | undefined
  if (reply?.slot == null) return
  // ADR-0503 d8: the viewer the request went to, not a recency pick that could rank another viewer first.
  const shown = await runLibraryScreenCommand('slot.focusLast', { kind: 'ReferenceGraph', slot_id: reply.slot })
  if (!shown.found) {
    console.warn(`[${ID}] the viewer sent to (${reply.slot}) could not be brought forward — it is no longer open`)
    throw new CommandFailure('NOT_FOUND', `[${ID}] the viewer sent to is no longer open`, { reason: VIEWER_CLOSED })
  }
}

/** The `reason` `showInReferenceGraph` rejects with when the slot it sent to closed before it came forward (a phone only). */
const VIEWER_CLOSED = 'viewer-closed'

/**
 * The line a screen shows when `showInReferenceGraph` rejected for `name`: an item the daemon finds no node for (`NOT_FOUND`) says
 * only that it is not in the graph — nothing more is known (nothing may refer to it, or its file may be gone); on a phone, no empty area for a
 * new viewer (nothing opened — ADR-0503 d7 · ADR-0059) and a viewer closed before it came forward say so; anything else is
 * the failure with its reason.
 */
export function graphFailureText(target: ShowTargetWord, name: string, error: unknown, why: (e: unknown) => string): string {
  // Checked before the item NOT_FOUND line: a closed viewer is also NOT_FOUND, but the item is in the graph.
  if (error instanceof CommandFailure && error.code === 'NOT_FOUND' && error.args?.reason === VIEWER_CLOSED) return t('graphLinks.viewerClosed')
  if ('item' in target && error instanceof CommandFailure && error.code === 'NOT_FOUND') return t('graphLinks.notInGraph')
  if (error instanceof CommandFailure && error.code === 'CONFLICT' && error.args?.reason === NO_EMPTY_SLOT) return t('graphLinks.noEmptySlot')
  return t('graphLinks.graphFailed', { name, why: why(error) })
}

/**
 * Whether a library item of `kind` (a `library.list` row kind) is a node of the graph — the rows that carry "Show in reference
 * graph" (PRD OD6, main's default Q10). A skill's or a hook's own file stands for its folder's node; a plain folder, a mount and a
 * file of no kind are no node.
 */
export function isGraphItemKind(kind: string | null | undefined): boolean {
  return kind != null && GRAPH_ITEM_KINDS.has(kind)
}

const GRAPH_ITEM_KINDS: ReadonlySet<string> = new Set(['Instruction', 'Skill', 'SkillFile', 'Hook', 'HookFile', 'Settings', 'Preset'])
