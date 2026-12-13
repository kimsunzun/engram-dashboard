// The window's drawing copy of the library view state — the shell is its authority (`src-tauri/src/layout/library_view.rs`); this
//   store only holds what the shell last sent and is written only by the shell's notices and its `view_states` read. A screen
//   gesture goes to the shell (`libraryActions`) and comes back here as a notice — never an optimistic write.
// Revisions (the module rules there): one counter for every notice; a notice not above the last applied for its stream is dropped
//   (`library-view:updated` = one stream per number, `library-views:collapse` = one), and a `view_states` read is the lower bound
//   for every stream. Listening starts before the read, so no notice can fall between them.
// `library-view:updated` reaches only windows showing that number, so a number shown later can hold a stale copy: every library slot
//   re-reads `view_states` when it mounts (`refreshLibraryViewStates`). The selection summary (`library-views:selection`, one stream)
//   reaches every window; the preset editor's ⇐ reads it, and takes the paths of another number from a fresh `view_states` read.
// ADR-0428

import { invoke } from '@tauri-apps/api/core'
import { listen } from '@tauri-apps/api/event'
import { create } from 'zustand'

import type { LibraryCollapseNotice } from '../../../src-tauri/bindings/LibraryCollapseNotice'
import type { LibrarySelection } from '../../../src-tauri/bindings/LibrarySelection'
import type { LibraryViewNotice } from '../../../src-tauri/bindings/LibraryViewNotice'
import type { LibraryViewState } from '../../../src-tauri/bindings/LibraryViewState'
import type { ViewStates } from '../../../src-tauri/bindings/ViewStates'

export type { LibrarySelection, LibraryViewState }

const EVT_LIBRARY_VIEW = 'library-view:updated'
const EVT_LIBRARY_COLLAPSE = 'library-views:collapse'
const EVT_LIBRARY_SELECTION = 'library-views:selection'
const CMD_VIEW_STATES = 'view_states'

/** One library number as the shell last sent it. */
export interface LibraryView {
  state: LibraryViewState
  canBack: boolean
  canForward: boolean
}

/** The shared open/closed set of the library headers (id → open); an id never set is absent and shows its own default. */
export type LibraryCollapse = Readonly<Record<string, boolean>>

interface LibraryViewStoreState {
  views: Partial<Record<number, LibraryView>>
  collapse: LibraryCollapse
  /** The open library slots, most recently focused first, with the kinds of their selection; `null` until the first read or notice. */
  selection: LibrarySelection | null
  /** The last failed `view_states` read, `null` once a read succeeds. */
  readError: string | null
}

const useStore = create<LibraryViewStoreState>(() => ({ views: {}, collapse: {}, selection: null, readError: null }))

/** The contact point with Tauri — tests plug in a fake. `listen` resolves to the registration's release. */
export interface LibraryViewIpc {
  listen(event: string, handler: (payload: unknown) => void): Promise<() => void>
  invoke<T>(cmd: string): Promise<T>
}

const tauriIpc: LibraryViewIpc = {
  listen: (event, handler) => listen(event, e => handler(e.payload)),
  invoke: cmd => invoke(cmd),
}

const viewRevs = new Map<number, number>()
let collapseRev = -1
let selectionRev = -1
let installing: Promise<boolean> | null = null

function viewOf(notice: LibraryViewNotice): LibraryView {
  return { state: notice.state, canBack: notice.can_back, canForward: notice.can_forward }
}

function applyView(notice: LibraryViewNotice): void {
  if (notice.revision <= (viewRevs.get(notice.number) ?? -1)) return
  viewRevs.set(notice.number, notice.revision)
  const view = viewOf(notice)
  useStore.setState(s => ({ views: { ...s.views, [notice.number]: view } }))
}

function applyCollapse(revision: number, collapse: LibraryCollapseNotice['collapse']): void {
  if (revision <= collapseRev) return
  collapseRev = revision
  const open: Record<string, boolean> = {}
  for (const [id, value] of Object.entries(collapse)) if (typeof value === 'boolean') open[id] = value
  useStore.setState({ collapse: open })
}

function applySelection(selection: LibrarySelection): void {
  if (selection.revision <= selectionRev) return
  selectionRev = selection.revision
  useStore.setState({ selection })
}

// The shell exports these shapes as types, so a mismatch means a broken build — dropped with a log rather than painted.
function isViewNotice(raw: unknown): raw is LibraryViewNotice {
  const n = raw as Partial<LibraryViewNotice> | null
  return typeof n?.revision === 'number' && typeof n.number === 'number' && typeof n.state === 'object' && n.state !== null
}

function isCollapseNotice(raw: unknown): raw is LibraryCollapseNotice {
  const n = raw as Partial<LibraryCollapseNotice> | null
  return typeof n?.revision === 'number' && typeof n.collapse === 'object' && n.collapse !== null
}

function isSelectionNotice(raw: unknown): raw is LibrarySelection {
  const n = raw as Partial<LibrarySelection> | null
  return typeof n?.revision === 'number' && Array.isArray(n.libraries)
}

/** Reads the whole view state and applies what is newer than what this window holds; a failure is kept in `readError` and logged. */
async function readViewStates(ipc: LibraryViewIpc): Promise<{ read: ViewStates } | { failed: string }> {
  try {
    const read = await ipc.invoke<ViewStates>(CMD_VIEW_STATES)
    for (const library of read.libraries) applyView(library)
    applyCollapse(read.revision, read.library_collapse)
    applySelection(read.selection)
    useStore.setState({ readError: null })
    return { read }
  } catch (e) {
    console.error(`[libraryViewStore] ${CMD_VIEW_STATES} failed: ${String(e)}`)
    useStore.setState({ readError: String(e) })
    return { failed: String(e) }
  }
}

/**
 * Reads the whole view state from the shell and applies what is newer than what this window holds. A failure is kept in
 * `readError` (and logged) — the slot shows it — and is also what this resolves to; `null` = the read succeeded.
 */
export async function refreshLibraryViewStates(ipc: LibraryViewIpc = tauriIpc): Promise<string | null> {
  const outcome = await readViewStates(ipc)
  return 'failed' in outcome ? outcome.failed : null
}

/**
 * Reads the whole view state as [`refreshLibraryViewStates`] does, and answers library `number`'s view from that read itself
 * (`null` = the read holds no such number) — not from this window's copy, where a newer notice that landed before the reply
 * wins. `failed` = the read's failure.
 */
export async function readLibraryViewFresh(
  number: number,
  ipc: LibraryViewIpc = tauriIpc,
): Promise<{ view: LibraryView | null } | { failed: string }> {
  const outcome = await readViewStates(ipc)
  if ('failed' in outcome) return outcome
  const library = outcome.read.libraries.find(l => l.number === number)
  return { view: library === undefined ? null : viewOf(library) }
}

/**
 * Starts listening to the shell's view-state notices — once per window; later calls wait for the same registration. Resolves
 * `true` when listening (then call [`refreshLibraryViewStates`]); `false` after a failure, kept in `readError` — the next call
 * tries again.
 */
export function installLibraryViewStore(ipc: LibraryViewIpc = tauriIpc): Promise<boolean> {
  installing ??= (async () => {
    const releases: Array<() => void> = []
    try {
      releases.push(
        await ipc.listen(EVT_LIBRARY_VIEW, raw => {
          if (isViewNotice(raw)) applyView(raw)
          else console.warn(`[libraryViewStore] ${EVT_LIBRARY_VIEW}: not the notice shape — dropped`, raw)
        }),
      )
      releases.push(
        await ipc.listen(EVT_LIBRARY_COLLAPSE, raw => {
          if (isCollapseNotice(raw)) applyCollapse(raw.revision, raw.collapse)
          else console.warn(`[libraryViewStore] ${EVT_LIBRARY_COLLAPSE}: not the notice shape — dropped`, raw)
        }),
      )
      releases.push(
        await ipc.listen(EVT_LIBRARY_SELECTION, raw => {
          if (isSelectionNotice(raw)) applySelection(raw)
          else console.warn(`[libraryViewStore] ${EVT_LIBRARY_SELECTION}: not the notice shape — dropped`, raw)
        }),
      )
      return true
    } catch (e) {
      for (const release of releases) release()
      installing = null
      console.error(`[libraryViewStore] listening failed: ${String(e)}`)
      useStore.setState({ readError: String(e) })
      return false
    }
  })()
  return installing
}

/** Library `number`'s view as the shell last sent it — `null` until the first read or notice for it. */
export function useLibraryView(number: number): LibraryView | null {
  return useStore(s => s.views[number] ?? null)
}

/** The selection summary (`library-views:selection`) as the shell last sent it — `null` until the first read or notice. */
export function useLibrarySelection(): LibrarySelection | null {
  return useStore(s => s.selection)
}

/** The header open set shared by Library 1–4 (`libraryView.setCollapse` ids — `library`, `detail.presets` …). */
export function useLibraryCollapse(): LibraryCollapse {
  return useStore(s => s.collapse)
}

/** The last failed `view_states` read or listen, `null` when none failed. */
export function useLibraryViewReadError(): string | null {
  return useStore(s => s.readError)
}

/** Tests only: forget every view, revision and registration. */
export function resetLibraryViewStoreForTest(): void {
  viewRevs.clear()
  collapseRev = -1
  selectionRev = -1
  installing = null
  useStore.setState({ views: {}, collapse: {}, selection: null, readError: null })
}
