// This window's preset draft views — the editors bound to the shell's drafts (`PresetDraftBinding`): the one listener of
//   `preset-draft:updated` routes each notice to the views of its key (`deliverEntry`, also for an entry a command of this window
//   answered outside an editor), and a structural rewrite's map (`map`, also handed over from
//   the command's own answer by `sendDraftMap`) to every view of that daemon first — an undo history may hold a mapped path although
//   its draft did not move, and a moved view must take its new key before the notice for that key is routed. Each view applies a map
//   once per operation.
// The registry also answers which views sit inside what a person closes (`viewsIn` — the close questions) and in which tab
//   (`useViewTabs` — the tab dot).
// ADR-0525 decision 3 · ADR-0522

import { useMemo, useSyncExternalStore } from 'react'

import {
  EVT_DRAFT_UPDATED,
  presetDrafts,
  type ApplyMapAnswer,
  type DraftMap,
  type DraftNotice,
  type DraftSnapshot,
  type MapNotice,
} from '../../api/presetDrafts'
import { pathKey } from '../../lib/libraryPath'
import type { PresetDraftBinding } from './presetDraftBinding'
import { useAllUnsaved, watchDrafts } from './draftSummary'

const bindings = new Set<PresetDraftBinding>()
const registryListeners = new Set<() => void>()
let version = 0
let listening: Promise<boolean> | null = null

function changed(): void {
  version += 1
  for (const listener of registryListeners) listener()
}

// The shell exports the shape as a type, so a mismatch means a broken build — dropped with a log rather than applied.
function isNotice(raw: unknown): raw is DraftNotice {
  const n = raw as Partial<DraftNotice> | null
  return typeof n?.daemon_id === 'string' && typeof n.path === 'string' && typeof n.rev === 'number'
}

function onUpdated(raw: unknown): void {
  if (!isNotice(raw)) {
    console.warn(`[draftViews] ${EVT_DRAFT_UPDATED}: not the notice shape — dropped`, raw)
    return
  }
  if (raw.map !== null) deliverMap(raw.daemon_id, raw.map)
  deliverEntry(raw)
}

/**
 * An entry for this window's views of its key — from a notice, or answered to a command this window sent outside an editor (the
 * shell mirrors a command's entry to the sending window only when it holds a second view of the key).
 */
export function deliverEntry(entry: DraftSnapshot): void {
  const key = pathKey(entry.path)
  for (const binding of [...bindings]) {
    if (binding.daemonId === entry.daemon_id && pathKey(binding.path) === key) binding.receive(entry)
  }
}

/** Starts listening once per window; a failed registration is logged and tried again by the next view. */
function listen(): void {
  listening ??= presetDrafts.listen(EVT_DRAFT_UPDATED, onUpdated).then(
    () => true,
    (e: unknown) => {
      console.error(`[draftViews] listening to ${EVT_DRAFT_UPDATED} failed: ${String(e)}`)
      listening = null
      return false
    },
  )
}

export function addBinding(binding: PresetDraftBinding): void {
  listen()
  watchDrafts(binding.daemonId)
  bindings.add(binding)
  changed()
}

export function removeBinding(binding: PresetDraftBinding): void {
  if (bindings.delete(binding)) changed()
}

/** A view's key moved (a structural rewrite). */
export function bindingMoved(): void {
  changed()
}

/** A structural rewrite of `daemonId`'s drafts: every view of that daemon in this window applies it (once per operation). */
export function deliverMap(daemonId: string, map: MapNotice): void {
  for (const binding of [...bindings]) if (binding.daemonId === daemonId) binding.applyMap(map)
}

/**
 * Sends a structural reply this window received to the shell (`draft_apply_map`), then applies the answered map here — before its
 * notice arrives, so an edit made meanwhile builds on the rewritten lists.
 */
export async function sendDraftMap(daemonId: string, map: DraftMap): Promise<ApplyMapAnswer> {
  const answer = await presetDrafts.applyMap(daemonId, map)
  deliverMap(daemonId, answer.map)
  return answer
}

/** The views inside `scope` (an element, or the whole window), in document order. */
export function viewsIn(scope: Node | null): PresetDraftBinding[] {
  const found: { binding: PresetDraftBinding; element: HTMLElement }[] = []
  for (const binding of bindings) {
    const element = binding.element()
    if (element !== null && element.isConnected && (scope === null || scope.contains(element))) found.push({ binding, element })
  }
  found.sort((a, b) => (a.element.compareDocumentPosition(b.element) & Node.DOCUMENT_POSITION_FOLLOWING ? -1 : 1))
  return found.map(f => f.binding)
}

function subscribe(listener: () => void): () => void {
  registryListeners.add(listener)
  return () => registryListeners.delete(listener)
}

/**
 * The views of this window with the tab (`data-view-id` of its tab canvas) each sits in — redrawn when a view comes, goes or its
 * key moves. A hidden tab keeps its views mounted (ADR-0056), so every tab of the window is counted.
 */
export function useViewTabs(): { daemonId: string; path: string; tab: string }[] {
  const at = useSyncExternalStore(subscribe, () => version)
  return viewTabsAt(at)
}

let cache: { at: number; rows: { daemonId: string; path: string; tab: string }[] } | null = null

function viewTabsAt(at: number): { daemonId: string; path: string; tab: string }[] {
  if (cache?.at === at) return cache.rows
  const rows: { daemonId: string; path: string; tab: string }[] = []
  for (const binding of bindings) {
    const tab = binding.element()?.closest('[data-view-id]')?.getAttribute('data-view-id')
    if (tab) rows.push({ daemonId: binding.daemonId, path: binding.path, tab })
  }
  cache = { at, rows }
  return rows
}

/** The tabs of this window that show a preset whose draft is unsaved (the shell's `dirty`, by `drafts:changed`) — the tab dot. */
export function useUnsavedTabs(): ReadonlySet<string> {
  const views = useViewTabs()
  const unsaved = useAllUnsaved()
  return useMemo(() => new Set(views.filter(v => unsaved[v.daemonId]?.[pathKey(v.path)] !== undefined).map(v => v.tab)), [views, unsaved])
}

/** Tests only: forget every view and the registration. */
export function resetDraftViewsForTest(): void {
  bindings.clear()
  listening = null
  cache = null
  changed()
}
