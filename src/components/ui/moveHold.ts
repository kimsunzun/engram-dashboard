// The hold that keeps a button that says yes from acting under a pointer something else moved there — shared by the PC connection
//   tab and its dialogs (`slots/settings/pcLink/peerUi.tsx` re-exports it) and the shared confirm dialog (`ConfirmDialog.tsx`, `hold`).
// ★Two halves★: the look follows React's render (`useHold`), and the press itself is checked against [`MoveClock`] at click time —
//   every move stamps the clock synchronously, so a click that lands before React has re-rendered the hold is refused too.
// ★One length for every hold★: the shared modal's guard (`MODAL_GUARD_MS`, ADR-0484).
// ADR-0394

import { useEffect, useRef, useState, type RefObject } from 'react'

import { MODAL_GUARD_MS } from './Modal'
import { followsModal } from './modalStack'

/** When something last moved the buttons that say yes (`performance.now()`) — read at click time (module head). */
export type MoveClock = { last: number }

/**
 * `true` while the buttons that say yes (and the two-step buttons) must not act: from the render in which `key` changes until
 * [`MODAL_GUARD_MS`] after it. ★Derived during render★ — the very commit that shows changed cards already shows them held. ★Counted by
 * change, not by value★: every change of `key` is a new revision and the timer settles only the revision it was started for, so a
 * return to an already settled key (A → B → A) is held again. The render that sees a change also stamps `clock`.
 */
export function useHold(key: string, clock?: MoveClock): boolean {
  const seen = useRef<{ key: string | null; revision: number }>({ key: null, revision: 0 })
  if (seen.current.key !== key) {
    seen.current = { key, revision: seen.current.revision + 1 }
    if (clock) clock.last = performance.now()
  }
  const revision = seen.current.revision
  const [settled, setSettled] = useState(0)
  useEffect(() => {
    const timer = setTimeout(() => setSettled(revision), MODAL_GUARD_MS)
    return () => clearTimeout(timer)
  }, [revision])
  return settled !== revision
}

/**
 * Whether the dialog of the caller shows a question a press meant for another one could answer unread (the second click of a double
 * click), so its acting buttons must be held: it came up over a modal of this window or within [`MODAL_GUARD_MS`] after one closed,
 * it is on top again (the caller calls the returned function from its `onTopAgain`), or `question` — what it asks now, never an
 * earlier value again — changed since it came up. A dialog that comes up on its own follows nothing.
 */
export function useFollowsModal(question?: string | number): [follows: boolean, again: () => void] {
  const [opened] = useState(() => ({ question, follows: followsModal(MODAL_GUARD_MS) }))
  const [covered, setCovered] = useState(false)
  return [opened.follows || covered || question !== opened.question, () => setCovered(true)]
}

/**
 * A counter that moves whenever the buttons may have moved without the cards changing: a box marked `data-peers-geom` inside `root`
 * (the slot, its sections, the request cards) or the scroll content changes size — a resized split, a card re-worded, an armed warning
 * row, a row added or removed — the scroll `viewport` scrolls, or the window is resized, comes to the front or becomes visible. Part
 * of the hold key; each move also stamps `clock` at once, before React renders. Without `ResizeObserver` only the events count.
 */
export function useGeometry(root: RefObject<HTMLElement | null>, viewport: RefObject<HTMLElement | null>, clock: MoveClock): number {
  const [moves, setMoves] = useState(0)
  // One observer and the boxes it watches, per setup: a Strict Mode re-run disconnects the first observer, so the second must watch
  //   every box again — a set that outlived its observer would skip them.
  const watch = useRef<{ observer: ResizeObserver; watched: WeakSet<Element> } | null>(null)
  useEffect(() => {
    const moved = () => {
      clock.last = performance.now()
      setMoves(n => n + 1)
    }
    const scroller = viewport.current
    scroller?.addEventListener('scroll', moved, { passive: true })
    window.addEventListener('resize', moved)
    window.addEventListener('focus', moved)
    document.addEventListener('visibilitychange', moved)
    if (typeof ResizeObserver !== 'undefined') {
      const sizes = new WeakMap<Element, string>()
      const observer = new ResizeObserver(entries => {
        let changed = false
        for (const entry of entries) {
          const size = `${entry.contentRect.width}x${entry.contentRect.height}`
          if (sizes.get(entry.target) !== size) {
            changed = changed || sizes.has(entry.target)
            sizes.set(entry.target, size)
          }
        }
        if (changed) moved()
      })
      watch.current = { observer, watched: new WeakSet() }
    }
    return () => {
      scroller?.removeEventListener('scroll', moved)
      window.removeEventListener('resize', moved)
      window.removeEventListener('focus', moved)
      document.removeEventListener('visibilitychange', moved)
      watch.current?.observer.disconnect()
      watch.current = null
    }
  }, [root, viewport, clock])
  // Watch new boxes after every render (cards come and go); a box is watched once per observer. The scroll content (the viewport's
  //   child) grows or shrinks on any row added or removed, which moves everything below it without resizing those boxes.
  useEffect(() => {
    const current = watch.current
    const el = root.current
    if (!current || !el) return
    const content = viewport.current?.firstElementChild
    for (const box of [el, ...(content ? [content] : []), ...Array.from(el.querySelectorAll('[data-peers-geom]'))]) {
      if (!current.watched.has(box)) {
        current.watched.add(box)
        current.observer.observe(box)
      }
    }
  })
  return moves
}
