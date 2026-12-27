// A finger for tests. jsdom has no media queries and makes a click and a contextmenu mouse events, which do not say what pointed: both are supplied here.

import { createEvent, fireEvent } from '@testing-library/react'
import { vi } from 'vitest'

/** Makes the main pointer a finger (or not) until `vi.unstubAllGlobals()`. */
export function mainPointer(kind: 'finger' | 'mouse'): void {
  vi.stubGlobal('matchMedia', (query: string) => ({
    matches: kind === 'finger' && query === '(pointer: coarse)',
    addEventListener: () => {},
    removeEventListener: () => {},
  }))
}

function sent(el: Element, name: 'click' | 'contextMenu', props: Record<string, unknown>, init: MouseEventInit = {}): Event {
  const e = createEvent[name](el, init)
  for (const [key, value] of Object.entries(props)) Object.defineProperty(e, key, { value })
  fireEvent(el, e)
  return e
}

/** A tap's click; `at` = its time (ms). */
export function tap(el: Element, at: number): void {
  sent(el, 'click', { pointerType: 'touch', timeStamp: at }, { detail: 1 })
}

/** A long press's contextmenu, with the press before it. */
export function longPress(el: Element, at: { x: number; y: number } = { x: 5, y: 5 }): Event {
  fireEvent.pointerDown(el, { pointerType: 'touch', pointerId: 7, button: 0, clientX: at.x, clientY: at.y })
  return sent(el, 'contextMenu', { pointerType: 'touch' }, { clientX: at.x, clientY: at.y })
}
