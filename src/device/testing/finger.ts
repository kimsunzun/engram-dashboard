// A finger for tests. jsdom has no media queries and makes a click and a contextmenu mouse events, which do not say what pointed: both are supplied here.

import { act, createEvent, fireEvent } from '@testing-library/react'
import { vi } from 'vitest'

import { installPresses, resetPressesForTest } from '../presses'

let watching = false
/** The page's listener, which `main.tsx` installs in the app. */
function watchPresses(): void {
  if (watching) return
  watching = true
  installPresses()
}

/** Makes the main pointer a finger (or not) until `vi.unstubAllGlobals()`, with no press before. */
export function mainPointer(kind: 'finger' | 'mouse'): void {
  watchPresses()
  resetPressesForTest()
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

/** A tap at `at` (ms), in Chromium's order: the pointer first, then the mouse events, the mousedown taking the focus from a text field, then the click. Each goes to `el` only while it is there. */
export function tap(el: Element, at: number): void {
  watchPresses()
  fireEvent.pointerDown(el, { pointerType: 'touch', pointerId: 7, button: 0 })
  fireEvent.pointerUp(el, { pointerType: 'touch', pointerId: 7, button: 0 })
  if (!el.isConnected) return
  const goesOn = fireEvent.mouseDown(el, { detail: 1 })
  const field = document.activeElement
  if (goesOn && field instanceof HTMLElement && field.matches('input, textarea') && !el.contains(field)) act(() => field.blur())
  if (!el.isConnected) return
  fireEvent.mouseUp(el, { detail: 1 })
  sent(el, 'click', { pointerType: 'touch', timeStamp: at }, { detail: 1 })
}

/** The rest of a double tap on `el`, 100 ms after the tap at `at`, and its dblclick. */
export function tapAgain(el: Element, at: number): void {
  tap(el, at + 100)
  fireEvent.doubleClick(el)
}

/** A mouse's right click, with the press before it; whether its default was left alone. */
export function rightClick(el: Element): boolean {
  watchPresses()
  fireEvent.pointerDown(el, { pointerType: 'mouse', button: 2 })
  return fireEvent.contextMenu(el, { button: 2 })
}

/** The contextmenu that comes when a selection handle is let go: no press before it, and a mouse by its own word (WebView 124). */
export function letGoOfHandle(el: Element): Event {
  return sent(el, 'contextMenu', { pointerType: 'mouse' })
}

/** A long press's contextmenu, with the press before it. */
export function longPress(el: Element, at: { x: number; y: number } = { x: 5, y: 5 }): Event {
  watchPresses()
  fireEvent.pointerDown(el, { pointerType: 'touch', pointerId: 7, button: 0, clientX: at.x, clientY: at.y })
  return sent(el, 'contextMenu', { pointerType: 'touch' }, { clientX: at.x, clientY: at.y })
}
