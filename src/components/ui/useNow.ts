// The one clock behind what a screen shows of time (ADR-0608, ui-conventions C87). One timer serves all who read it, armed for the next of them that is due,
//   and none runs for a tab that is not shown. Words of a time are `TimeText`'s; this hook alone is for what changes with time and is no such words.

import { useEffect, useReducer } from 'react'

import { useTabShown } from './tabShown'

const HOUR = 3_600_000

const wallClock = () => Date.now()
const steadyClock = () => performance.now()

interface Reader {
  due: number
  clock: () => number
  redraw: () => void
}
const readers = new Set<Reader>()
let timer: ReturnType<typeof setTimeout> | undefined

function arm(): void {
  clearTimeout(timer)
  timer = undefined
  if (readers.size === 0) return
  const wait = Math.min(...[...readers].map(reader => reader.due - reader.clock()))
  timer = setTimeout(redrawDue, Math.max(0, Math.ceil(wait)))
}

function redrawDue(): void {
  for (const reader of readers) {
    if (reader.due > reader.clock()) continue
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
  const clock = steady ? steadyClock : wallClock
  const now = clock()
  const wait = until(now)
  // After every draw: counted from the time that draw showed, so a change between the draw and this is not missed.
  useEffect(() => {
    if (!shown || wait === Infinity) return
    const reader = { due: now + Math.min(wait, HOUR), clock, redraw }
    readers.add(reader)
    arm()
    return () => {
      readers.delete(reader)
      arm()
    }
  })
  return now
}
