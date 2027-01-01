// ADR-0586 decision 1: the state that blocks the whole PC connection page. It is said once, in the line at the top of This PC; what the daemon refuses then
//   is off, and a dialog takes a refusal `blocked` off its line ([`useForgetBlocked`]). ★A new state word of the daemon gets its line here★; one that is not here blocks without a button.
// ADR-0607 decision 1: ★a daemon that is not reached is no block★ — the connection band says it for the whole app, and a press then is refused like any other.

import { createContext, useContext, useEffect, useLayoutEffect, useMemo, useState } from 'react'

import type { PeerState } from '../../../../crates/engram-dashboard-protocol/bindings/PeerState'
import { SHOW_AFTER_MS } from '../../../components/ui/daemonWait'
import { usePeerStore } from '../../../store/peerStore'

/** What ends a block: a question of Engram, by its kind, or a new ID key. */
export type WayOut = 'acceptList' | 'adopt' | 'newKey'

export interface PageBlock {
  /** The daemon's state word. */
  word: string
  /** The daemon tries to get out of it by itself. */
  retrying: boolean
  /** The way out a person has here; `null` = none. */
  way: WayOut | null
}

const FREE: ReadonlySet<string> = new Set(['ready', 'no_identity'])

const WAY: ReadonlyMap<string, WayOut> = new Map([
  ['list_changed_outside', 'acceptList'],
  ['list_corrupt', 'acceptList'],
  ['adopt_or_fresh', 'adopt'],
  ['key_unreadable', 'newKey'],
])

/** What blocks the page in `state`; `null` = nothing. */
export function pageBlock({ state, retrying }: Pick<PeerState, 'state' | 'retrying'>): PageBlock | null {
  if (FREE.has(state)) return null
  return { word: state, retrying: retrying === true, way: WAY.get(state) ?? null }
}

/**
 * `state` has no PC and no phone with `id`, and its list is the one that counts: in a state that blocks the page the daemon holds no list, or not the one
 * in the file, so an ID missing from it says nothing.
 */
export function listLacks(state: PeerState, id: string): boolean {
  return pageBlock(state) === null && !state.pcs.some(pc => pc.id === id) && state.phones?.some(phone => phone.id === id) !== true
}

/** Since when the state blocks, so that a page opened later does not wait anew; `null` = it does not. */
let since: number | null = null
const track = () => {
  const { state } = usePeerStore.getState()
  since = state === null || pageBlock(state) === null ? null : (since ?? Date.now())
}
track()
usePeerStore.subscribe(track)

/**
 * The block the page shows now. ★One without a button shows only once it has lasted [`SHOW_AFTER_MS`]★, so that the start of the app does not flash it
 * (Microsoft's advice for the InfoBar).
 */
export function usePageBlock(state: PeerState | null): PageBlock | null {
  const word = state?.state
  const retrying = state?.retrying
  const block = useMemo(() => (word === undefined ? null : pageBlock({ state: word, retrying: retrying === true })), [word, retrying])
  const waits = block !== null && block.way === null
  const from = since
  /** The block that has lasted long enough, by its start. */
  const [lasted, setLasted] = useState<number | null>(null)
  useEffect(() => {
    if (!waits || from === null) return
    const timer = setTimeout(() => setLasted(from), Math.max(0, from + SHOW_AFTER_MS - Date.now()))
    return () => clearTimeout(timer)
  }, [waits, from])
  const shown = !waits || from === null || lasted === from || Date.now() - from >= SHOW_AFTER_MS
  return shown ? block : null
}

/** The block the page around it shows now ([`usePageBlock`]) — for its rows and its dialogs. */
export const PageBlockContext = createContext<PageBlock | null>(null)

/** The page is blocked. */
export const useBlocked = (): boolean => useContext(PageBlockContext) !== null

/** Calls `forget` once the page is blocked while `refused` — something on it is a refusal for a block — so that it does not come back when the block ends. */
export function useForgetBlocked(block: PageBlock | null, refused: boolean, forget: () => void): void {
  useLayoutEffect(() => {
    if (block !== null && refused) forget()
  }, [block, refused]) // eslint-disable-line react-hooks/exhaustive-deps
}
