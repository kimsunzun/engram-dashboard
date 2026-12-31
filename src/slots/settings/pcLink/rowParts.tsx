// What the lists of the PC connection page share — PCs, phones, those asking to connect, nearby PCs: how long ago, a name from outside, and where the
//   focus goes when a row leaves with it.

import { useContext, useLayoutEffect, useRef, type ReactNode, type RefObject } from 'react'

import type { PeerStatePc } from '../../../../crates/engram-dashboard-protocol/bindings/PeerStatePc'
import { GroupOffContext } from '../../../components/ui/groupOff'
import { SettingsRow } from '../../../components/ui/SettingsParts'
import { useNow } from '../../../components/ui/useNow'
import { t } from '../../../i18n'
import { perLanguage } from '../../../i18n/intlLocale'
import { idEnd, OnlineWord, Outside, Sentence } from './peerUi'

// ADR-0373: in the locale of the UI language.
const relative = perLanguage(locale => new Intl.RelativeTimeFormat(locale, { numeric: 'auto' }))

/** How long before `now` (`useNow`) `ms` (Unix milliseconds) was, in the UI language — a time ahead of this PC's clock reads as now. */
export function ago(ms: number, now: number): string {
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

/** For an element in the line that says what blocks the page: finds the [Copy] of this PC's ID, which stays when the line goes with the focus; `null` = not there. */
export function idCopyBeside(el: Element | null): (() => HTMLElement | null) | null {
  const page = el?.closest(`[data-testid="${STATE_LINE}"]`)?.closest('[data-testid="settings-pc-connection"]')
  return page ? () => page.querySelector<HTMLElement>(`[data-testid="${ID_COPY}"]`) : null
}
export const STATE_LINE = 'pc-state-line'
export const ID_COPY = 'pc-id-copy'

/** What a list says when it has no row, dimmed one step — or as the rest of its group, when that is off. */
export function EmptyRow({ children }: { children: ReactNode }) {
  const off = useContext(GroupOffContext)
  return <SettingsRow name={<span className={off ? undefined : 'text-muted'}>{children}</span>} />
}

/** The colour of the state beside its word, which says it: connected, something to do, not connected. */
const STATE_DOT = { online: 'var(--status-running)', offline: 'var(--text-muted)' } as Record<string, string | undefined>

export function StateDot({ online }: { online: string }) {
  return (
    // The look makes the dot of this colour, dimmed in a row that is off (`uiParts.css`).
    <span aria-hidden="true" className="ui-state-dot" style={{ color: STATE_DOT[online] ?? 'var(--status-blocked)' }} />
  )
}

/** Goes on an element of a row: calls `lost` as that element goes, with its row or alone, while the focus is inside the row — before the browser drops that focus.
 *  ★Who hands that focus on does it with `preventScroll`★: the row may have gone by itself, and then the page does not move (ui-rules R56). */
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

/** A name a PC announces, else its ID end — unauthenticated, so the line under a name always has the ID end ([`announcedLine`]). */
export function AnnouncedName({ name, id }: { name: string | null; id: string }) {
  return name !== null ? <Outside>{name}</Outside> : <Outside mono>{idEnd(id)}</Outside>
}

/** The second line of a row under an [`AnnouncedName`]: `line` with the ID end, `short` where that is the title already. */
export function announcedLine(row: { name: string | null; id: string }, line: (end: string) => string, short: () => string): string {
  return row.name !== null ? line(endOf(row.id)) : short()
}

/** One state for a listed PC: the page's words for connected, waiting for the other PC and disconnected, the daemon's words for the rest. */
export function PcState({ pc }: { pc: PeerStatePc }) {
  switch (pc.online) {
    case 'online':
      return <>{t('pcLink.stateConnected')}</>
    case 'refused':
      return <Sentence text={t('pcLink.stateRequested', { name: '{name}' })} values={{ name: pc.name }} />
    case 'offline':
      return <Disconnected lastConnectedMs={pc.last_connected_ms} />
    default:
      return <OnlineWord word={pc.online} />
  }
}

/** "Disconnected", with when it was last connected where that is known. */
export function Disconnected({ lastConnectedMs }: { lastConnectedMs: number | null }) {
  const now = useNow(lastConnectedMs)
  const word = t('pcLink.stateDisconnected')
  return <>{lastConnectedMs === null ? word : `${word} · ${t('pcLink.lastConnected', { when: ago(lastConnectedMs, now) })}`}</>
}

/** The last time a row had: `lastConnectedMs`, or the one before while there is none — the daemon is not reached (`peerStore.ts`), or a link that was cut is
 *  still closing. For a hidden text that keeps the row's height (ui-rules R56), never to be shown. */
export function useLastKnown(lastConnectedMs: number | null): number | null {
  const known = useRef(lastConnectedMs)
  known.current = lastConnectedMs ?? known.current
  return known.current
}

/** The ID end in a sentence that calls it that. */
export const endOf = (id: string) => idEnd(id).slice(1)
