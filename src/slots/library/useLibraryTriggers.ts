// The library screens' re-fetch causes. The window-wide ones (library, agent list or profile list changed; link back; window focus)
//   are held once per window while any library slot is mounted, so one signal marks the reads stale once however many slots show;
//   each slot adds its own two: becoming visible, and the focus entering it from outside. A window focus and the focus entry it
//   brings come in the same task, in either order — they count as one signal. Every cause calls `invalidateLibrary`, which also
//   queues a follow-up read for a read already in flight (`libraryQueries`). No periodic re-fetch (R19).
// ADR-0426

import { useEffect, type RefObject } from 'react'

import { agentClient } from '../../api/clientFactory'
import { changeTriggers, slotVisibleTrigger, windowFocusTrigger, type Trigger } from '../libraryTriggers'
import { invalidateLibrary } from './libraryQueries'

/** Fires when the focus enters `element` from outside it — moves inside it (a click from row to row) do not. */
export function focusEntryTrigger(element: Element): Trigger {
  return fire => {
    const onFocusIn = (e: Event) => {
      const from = (e as FocusEvent).relatedTarget
      if (!(from instanceof Node && element.contains(from))) fire()
    }
    element.addEventListener('focusin', onFocusIn)
    return () => element.removeEventListener('focusin', onFocusIn)
  }
}

function refetch(): void {
  void invalidateLibrary()
}

let focusTurn = false

/** The first focus signal of a task re-fetches; the rest of that task's focus signals are the same focus. */
function focusSignal(): void {
  if (focusTurn) return
  focusTurn = true
  // The end of the current task — not a delay: everything the one focus change dispatches has run by then.
  setTimeout(() => {
    focusTurn = false
  }, 0)
  refetch()
}

let holders = 0
let releaseWindow: (() => void) | null = null

function holdWindowTriggers(): () => void {
  if (holders++ === 0) {
    const releases = [...changeTriggers(agentClient).map(trigger => trigger(refetch)), windowFocusTrigger(focusSignal)]
    releaseWindow = () => {
      for (const release of releases) release()
    }
  }
  return () => {
    if (--holders === 0) {
      releaseWindow?.()
      releaseWindow = null
    }
  }
}

export function useLibraryTriggers(ref: RefObject<HTMLElement | null>): void {
  useEffect(() => {
    const element = ref.current
    if (!element) return
    const releases = [holdWindowTriggers(), slotVisibleTrigger(element)(refetch), focusEntryTrigger(element)(focusSignal)]
    return () => {
      for (const release of releases) release()
    }
  }, [ref])
}
