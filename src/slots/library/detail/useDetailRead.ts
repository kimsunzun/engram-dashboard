// The detail body's read guards (PRD R15 · SD16): read only the selected item, only once the selection has stayed put for
//   `READ_SETTLE_MS` (stepping with ↑ / ↓ sends no read per row); keep the last body up to `KEEP_OLD_MS` after the selection
//   moves (Dolphin's information panel), so a quick step does not flash an empty pane; never show an answer for an item no longer
//   selected. Each read is keyed by its path in the library query cache, so a late answer lands only under its own path.

import { useEffect, useState } from 'react'

import type { LibraryReadOk } from '../../../api/busTypes'
import { useLibraryRead } from '../libraryQueries'

export const READ_SETTLE_MS = 200
export const KEEP_OLD_MS = 100

/** `value` once it has not changed for `delayMs`; `undefined` until then. */
export function useSettled<T>(value: T, delayMs: number): T | undefined {
  const [settled, setSettled] = useState<{ value: T } | undefined>(undefined)
  useEffect(() => {
    const timer = setTimeout(() => setSettled({ value }), delayMs)
    return () => clearTimeout(timer)
  }, [value, delayMs])
  return settled !== undefined && Object.is(settled.value, value) ? settled.value : undefined
}

export interface DetailRead {
  /** The read to draw — the selected item's, or the previous item's while it is kept. */
  data: LibraryReadOk | undefined
  /** The path `data` belongs to. */
  dataPath: string | null
  /** The selected item's read failed (and nothing of it is held). */
  error: Error | null
}

export function useDetailRead(path: string): DetailRead {
  const settled = useSettled(path, READ_SETTLE_MS)
  const read = useLibraryRead(settled ?? null)
  const current = settled !== undefined ? read.data : undefined

  const [last, setLast] = useState<{ path: string; data: LibraryReadOk } | null>(null)
  useEffect(() => {
    if (settled !== undefined && current !== undefined) setLast({ path: settled, data: current })
  }, [settled, current])

  // The path whose keep time has run out; until it names the selected path, the last body still shows.
  const [expired, setExpired] = useState<string | null>(null)
  useEffect(() => {
    const timer = setTimeout(() => setExpired(path), KEEP_OLD_MS)
    return () => clearTimeout(timer)
  }, [path])

  if (current !== undefined) return { data: current, dataPath: path, error: null }
  if (last !== null && (last.path === path || expired !== path)) return { data: last.data, dataPath: last.path, error: null }
  return { data: undefined, dataPath: null, error: settled !== undefined ? read.error : null }
}
