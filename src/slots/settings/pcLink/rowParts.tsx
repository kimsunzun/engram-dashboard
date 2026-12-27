// What the lists of the PC connection page share — PCs, phones, those asking to connect, nearby PCs: how long ago, a name from outside, and where the
//   focus goes when a row leaves with it.

import { useLayoutEffect, useRef, type RefObject } from 'react'

import { perLanguage } from '../../../i18n/intlLocale'
import { idEnd, Outside } from './peerUi'

// ADR-0373: in the locale of the UI language.
const relative = perLanguage(locale => new Intl.RelativeTimeFormat(locale, { numeric: 'auto' }))

/** How long ago `ms` (Unix milliseconds) was, in the UI language — a time ahead of this PC's clock reads as now. */
export function ago(ms: number, now: number = Date.now()): string {
  const s = Math.max(0, Math.round((now - ms) / 1000))
  if (s < 60) return relative().format(-s, 'second')
  if (s < 3600) return relative().format(-Math.floor(s / 60), 'minute')
  if (s < 86400) return relative().format(-Math.floor(s / 3600), 'hour')
  return relative().format(-Math.floor(s / 86400), 'day')
}

/** The element of the page marked `testId` — a settings part hands out no ref of its own. */
export function sectionOf(page: RefObject<HTMLElement | null>, testId: string): HTMLElement | null {
  return page.current?.querySelector<HTMLElement>(`[data-testid="${testId}"]`) ?? null
}

/** The colour of the state beside its word, which says it: connected, something to do, not connected. */
const STATE_DOT = { online: 'var(--status-running)', offline: 'var(--text-muted)' } as Record<string, string | undefined>

export function StateDot({ online }: { online: string }) {
  return (
    <span aria-hidden="true" className="mr-[7px] inline-block size-2 rounded-full" style={{ background: STATE_DOT[online] ?? 'var(--status-blocked)' }} />
  )
}

/** Goes on an element of a row: calls `lost` as that element goes, with its row or alone, while the focus is inside the row — before the browser drops that focus. */
export function useLostFocus(lost: () => void): RefObject<HTMLSpanElement | null> {
  const inRow = useRef<HTMLSpanElement>(null)
  const latest = useRef(lost)
  latest.current = lost
  // A layout cleanup runs while the row is still in the document, so the focus can still be seen inside it.
  useLayoutEffect(() => {
    const row = inRow.current?.closest('.ui-settings-row')
    return () => {
      if (row?.contains(document.activeElement)) latest.current()
    }
  }, [])
  return inRow
}

/** A name a PC announces, else its ID end — unauthenticated, so the line under it always has the ID end. */
export function AnnouncedName({ name, id }: { name: string | null; id: string }) {
  return name !== null ? <Outside>{name}</Outside> : <Outside mono>{idEnd(id)}</Outside>
}

/** The ID end in a sentence that calls it that. */
export const endOf = (id: string) => idEnd(id).slice(1)
