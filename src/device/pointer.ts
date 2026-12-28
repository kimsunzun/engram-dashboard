// How the person points, for the components: a finger gets menus, areas and taps a mouse does not need. ★Never the device★ (ui-conventions C32): a tablet
//   with a mouse drags, a PC with a touch screen as its main pointer gets the touch look. CSS asks the same with `pointer: coarse` and `hover: none` (`touch.css`).
// ★A press counts as a finger's only where the main pointer is one (`presses.ts`)★: a laptop with a mouse and a touch screen has no ⋮ and no
//   menu items for dragging, so a touch there does what it does without this layer. ui-rules R43 says which rule asks for the press.

import { useSyncExternalStore } from 'react'

const COARSE = '(pointer: coarse)'

/** The main pointer is a finger. */
export function coarsePointer(): boolean {
  return typeof window.matchMedia === 'function' && window.matchMedia(COARSE).matches
}

function subscribe(changed: () => void): () => void {
  if (typeof window.matchMedia !== 'function') return () => {}
  const list = window.matchMedia(COARSE)
  list.addEventListener('change', changed)
  return () => list.removeEventListener('change', changed)
}

export function useCoarsePointer(): boolean {
  return useSyncExternalStore(subscribe, coarsePointer)
}

/** The smallest height of a row a finger presses. */
export const TOUCH_ROW_PX = 48

/** The height of a virtual list's rows: `px`, or a finger's. */
export function useRowHeight(px: number): number {
  return useCoarsePointer() ? Math.max(px, TOUCH_ROW_PX) : px
}
