// The one clock behind what a screen shows of time (ADR-0608, ui-conventions C87). One timer serves all who read it, armed for the next of them that is due,
//   and none runs for a tab that is not shown. Words of a time are drawn by `TimeText`. The hook alone serves what changes with time and is no such words, and a
//   part that has such words inside a longer text or an attribute: its `until` is then no later than `untilNextWords` of each of them.
// ★When a reader is due is kept on `performance.now()`, also for one that reads Unix time★: kept in Unix time, a PC clock set back by an hour would hold the
//   next draw back by that hour.

import { useEffect, useReducer } from 'react'

import { useTabShown } from './tabShown'

const HOUR = 3_600_000

interface Reader {
  /** On `performance.now()`. */
  due: number
  redraw: () => void
}
const readers = new Set<Reader>()
let timer: ReturnType<typeof setTimeout> | undefined

function arm(): void {
  clearTimeout(timer)
  timer = undefined
  if (readers.size === 0) return
  const next = Math.min(...[...readers].map(reader => reader.due))
  timer = setTimeout(redrawDue, Math.max(0, Math.ceil(next - performance.now())))
}

function redrawDue(): void {
  const now = performance.now()
  for (const reader of readers) {
    if (reader.due > now) continue
    // Its next draw signs it up again.
    readers.delete(reader)
    reader.redraw()
  }
  arm()
}

/**
 * The time now in milliseconds: Unix time, or with `steady` `performance.now()`, which a change of the PC's clock does not move.
 * @param until how long after `now` the caller is to be drawn anew; `Infinity` = never. It is at the latest after an hour. Only the caller is drawn: call the
 *   hook in the part that changes alone.
 */
export function useNow(until: (now: number) => number, steady = false): number {
  const shown = useTabShown()
  const [, redraw] = useReducer((n: number) => n + 1, 0)
  const drawnAt = performance.now()
  const now = steady ? drawnAt : Date.now()
  const wait = until(now)
  // After every draw: counted from the time that draw showed, so a change between the draw and this is not missed.
  useEffect(() => {
    if (!shown || wait === Infinity) return
    const reader = { due: drawnAt + Math.min(wait, HOUR), redraw }
    readers.add(reader)
    arm()
    return () => {
      readers.delete(reader)
      arm()
    }
  })
  return now
}
