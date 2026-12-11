// A library slot's re-fetch causes, wired once per slot: the library viewers' shared set (`libraryTriggers` — library changed, agent
//   or profile list changed, link back, slot shown, window focused) plus the focus entering the slot from outside it. Each marks
//   every library read stale (`invalidateLibrary`); TanStack merges the re-fetches of several slots. No periodic re-fetch (R19).
// ADR-0426

import { useEffect, type RefObject } from 'react'

import { agentClient } from '../../api/clientFactory'
import { libraryTriggers, type Trigger } from '../libraryTriggers'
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

export function useLibraryTriggers(ref: RefObject<HTMLElement | null>): void {
  useEffect(() => {
    const element = ref.current
    if (!element) return
    const fire = () => {
      void invalidateLibrary()
    }
    const releases = [...libraryTriggers(agentClient, element), focusEntryTrigger(element)].map(trigger => trigger(fire))
    return () => {
      for (const release of releases) release()
    }
  }, [ref])
}
