// Which presets hold unsaved drafts, for this window's surfaces — "N unsaved ▾", the row ● and the tab dot (SD9): the dirty drafts of
//   each daemon a surface asked about, read from the shell (`draft_list`) and kept by its `drafts:changed` events, with the ⚠ of
//   `drafts:unwritten`. The list is read again whenever the library screens re-read (`invalidateLibrary` — a library change, the link
//   coming back, a window focus).
// ★A list answer an event overtook is not shown★ (`read`): neither carries a sequence number, so it may be the older of the two. The
//   event stands and the list is read again. Two events are taken in the order they arrive.
// ADR-0525 · ADR-0338 decision 10

import { useMemo } from 'react'
import { create } from 'zustand'

import {
  EVT_DRAFTS_CHANGED,
  EVT_DRAFTS_UNWRITTEN,
  draftFailureText,
  presetDrafts,
  type DraftList,
  type DraftsChanged,
  type DraftsUnwritten,
} from '../../api/presetDrafts'
import { escapeControls } from '../../lib/launchText'
import { pathKey } from '../../lib/libraryPath'

/** One dirty draft. */
export interface UnsavedRow {
  path: string
  saving: boolean
}

interface SummaryState {
  /** By daemon id, then by path identity (`pathKey`). */
  daemons: Readonly<Record<string, Readonly<Record<string, UnsavedRow>>>>
  /** Some dirty draft could not be written to disk (⚠). */
  unwritten: boolean
  /** The daemons whose list was read at least once — before that, an absent row says nothing. */
  read: Readonly<Record<string, true>>
}

const useStore = create<SummaryState>(() => ({ daemons: {}, unwritten: false, read: {} }))

/** The daemons a surface asked about — read again on each library re-read. */
const watched = new Set<string>()
let listening: Promise<boolean> | null = null
/** How many events were applied — a list answer is current only if none was since its read was sent. */
let events = 0

function setRow(daemonId: string, path: string, row: UnsavedRow | null): void {
  useStore.setState(s => {
    const rows = { ...(s.daemons[daemonId] ?? {}) }
    if (row === null) delete rows[pathKey(path)]
    else rows[pathKey(path)] = row
    return { daemons: { ...s.daemons, [daemonId]: rows } }
  })
}

// The shell exports these shapes as types, so a mismatch means a broken build — dropped with a log rather than applied.
function isChanged(raw: unknown): raw is DraftsChanged {
  const n = raw as Partial<DraftsChanged> | null
  return typeof n?.daemon_id === 'string' && typeof n.path === 'string' && typeof n.dirty === 'boolean' && typeof n.saving === 'boolean'
}

function isUnwritten(raw: unknown): raw is DraftsUnwritten {
  return typeof (raw as Partial<DraftsUnwritten> | null)?.failed === 'boolean'
}

function listen(): void {
  listening ??= (async () => {
    const releases: Array<() => void> = []
    try {
      releases.push(
        await presetDrafts.listen(EVT_DRAFTS_CHANGED, raw => {
          if (!isChanged(raw)) {
            console.warn(`[draftSummary] ${EVT_DRAFTS_CHANGED}: not the notice shape — dropped`, raw)
            return
          }
          events += 1
          setRow(raw.daemon_id, raw.path, raw.dirty ? { path: raw.path, saving: raw.saving } : null)
        }),
      )
      releases.push(
        await presetDrafts.listen(EVT_DRAFTS_UNWRITTEN, raw => {
          if (!isUnwritten(raw)) {
            console.warn(`[draftSummary] ${EVT_DRAFTS_UNWRITTEN}: not the notice shape — dropped`, raw)
            return
          }
          events += 1
          useStore.setState({ unwritten: raw.failed })
        }),
      )
      return true
    } catch (e) {
      for (const release of releases) release()
      listening = null
      console.error(`[draftSummary] listening failed: ${escapeControls(String(e))}`)
      return false
    }
  })()
}

/** Reads `daemonId`'s list; `false` = the read failed (logged). */
async function read(daemonId: string): Promise<boolean> {
  // Before the events are heard, one between the answer and the registration would be missed.
  await listening
  try {
    let list: DraftList
    let sentAt: number
    do {
      sentAt = events
      list = await presetDrafts.list(daemonId)
    } while (events !== sentAt)
    const rows: Record<string, UnsavedRow> = {}
    for (const row of list.drafts) rows[pathKey(row.path)] = { path: row.path, saving: row.saving }
    useStore.setState(s => ({ daemons: { ...s.daemons, [daemonId]: rows }, unwritten: list.unwritten, read: { ...s.read, [daemonId]: true } }))
    return true
  } catch (e) {
    console.error(`[draftSummary] draft_list failed: ${escapeControls(draftFailureText(e))}`)
    return false
  }
}

/** Keeps `daemonId`'s dirty drafts: listens once per window and reads its list the first time it is asked for. */
export function watchDrafts(daemonId: string): void {
  listen()
  if (watched.has(daemonId)) return
  watched.add(daemonId)
  void read(daemonId)
}

/** Keeps `daemonId`'s dirty drafts and reads its list now; `false` = that read failed — the caller may try again. */
export function readDraftList(daemonId: string): Promise<boolean> {
  listen()
  watched.add(daemonId)
  return read(daemonId)
}

/** The paths of `daemonId`'s dirty drafts as they are kept now — after [`readDraftList`] answered `true`. */
export function unsavedPaths(daemonId: string): string[] {
  return Object.values(useStore.getState().daemons[daemonId] ?? {}).map(row => row.path)
}

/** Reads every watched daemon's list again (the library screens re-read — `invalidateLibrary`). */
export function rereadDrafts(): void {
  for (const daemonId of watched) void read(daemonId)
}

/** The dirty drafts of `daemonId` by path, and the ⚠; `null` = no daemon known yet (nothing listed). */
export function useUnsavedDrafts(daemonId: string | null): { rows: UnsavedRow[]; unwritten: boolean } {
  const rows = useStore(s => (daemonId === null ? undefined : s.daemons[daemonId]))
  const unwritten = useStore(s => s.unwritten)
  const list = useMemo(() => Object.values(rows ?? {}).sort((a, b) => (a.path < b.path ? -1 : a.path > b.path ? 1 : 0)), [rows])
  return { rows: list, unwritten }
}

/** The path identities (`pathKey`) of `daemonId`'s dirty drafts. */
export function useUnsavedKeys(daemonId: string | null): ReadonlySet<string> {
  const rows = useStore(s => (daemonId === null ? undefined : s.daemons[daemonId]))
  return useMemo(() => new Set(Object.keys(rows ?? {})), [rows])
}

/** Every daemon's dirty drafts, as `daemonId` → path identities. */
export function useAllUnsaved(): Readonly<Record<string, Readonly<Record<string, UnsavedRow>>>> {
  return useStore(s => s.daemons)
}

/** The daemons whose dirty drafts have been read. */
export function useDraftsRead(): Readonly<Record<string, true>> {
  return useStore(s => s.read)
}

/** Tests only: forget every row, daemon and registration. */
export function resetDraftSummaryForTest(): void {
  watched.clear()
  listening = null
  useStore.setState({ daemons: {}, unwritten: false, read: {} })
}
