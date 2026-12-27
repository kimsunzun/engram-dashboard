// How the person points, for the components: a finger gets menus, areas and taps a mouse does not need. ★Never the device★ (ADR-0551): a tablet with
//   a mouse drags, a PC with a touch screen as its main pointer gets the touch look. CSS asks the same with `pointer: coarse` and `hover: none` (`touch.css`).

import { useSyncExternalStore, type SyntheticEvent } from 'react'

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

/** Whether a finger made this click or contextmenu — Chromium sends both as pointer events; a synthetic one says nothing. */
export function byTouch(e: SyntheticEvent): boolean {
  return (e.nativeEvent as Partial<PointerEvent>).pointerType === 'touch'
}

/** Marks text a long press selects instead of opening the menu around it. */
export const TOUCH_SELECTS = { 'data-touch-selects': '' } as const

/** A long press on text to read or to type in: the system's selection, not our menu. */
export function longPressSelects(e: SyntheticEvent): boolean {
  if (!byTouch(e) || !(e.target instanceof Element)) return false
  return e.target.closest('[data-touch-selects], input, textarea') !== null
}
