// The time now, for words that say how long ago something was. It moves on as often as the unit they show does (ui-conventions C83): every second under a
//   minute, every minute under an hour, else every hour. One timer serves all of them, armed for the next words due, and none runs for a tab that is not
//   shown. Only what calls the hook is drawn anew: call it in the part that holds the words alone.

import { useEffect, useReducer } from 'react'

import { useTabShown } from './tabShown'

const SECOND = 1000
const HOUR = 3600 * SECOND

/** How long after `now` words about `since` change. They round to the second and cut to the larger units, as `ago` (`slots/settings/pcLink/rowParts.tsx`) does. */
function untilNextWords(since: number, now: number): number {
  const s = Math.max(0, Math.round((now - since) / SECOND))
  const unit = s < 60 ? 1 : s < 3600 ? 60 : 3600
  // Rounded up from the half second before. A time far ahead of this PC's clock is looked at again by the hour.
  return Math.min((Math.floor(s / unit) + 1) * unit * SECOND - SECOND / 2 - (now - since), HOUR)
}

interface Words {
  since: number
  due: number
  redraw: () => void
}
const shownWords = new Set<Words>()
let timer: ReturnType<typeof setTimeout> | undefined

function arm(): void {
  clearTimeout(timer)
  timer = undefined
  if (shownWords.size === 0) return
  const next = Math.min(...[...shownWords].map(words => words.due))
  timer = setTimeout(redrawDue, Math.max(0, next - Date.now()))
}

function redrawDue(): void {
  const now = Date.now()
  for (const words of shownWords) {
    if (words.due > now) continue
    words.due = now + untilNextWords(words.since, now)
    words.redraw()
  }
  arm()
}

/** The time now (Unix milliseconds), for words about `since`; `null` = there are none. */
export function useNow(since: number | null): number {
  const shown = useTabShown()
  const [, redraw] = useReducer((n: number) => n + 1, 0)
  useEffect(() => {
    if (since === null || !shown) return
    const now = Date.now()
    const words = { since, due: now + untilNextWords(since, now), redraw }
    shownWords.add(words)
    arm()
    return () => {
      shownWords.delete(words)
      arm()
    }
  }, [since, shown])
  return Date.now()
}
