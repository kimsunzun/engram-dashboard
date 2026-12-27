// The person's latest press, for the whole page: whether a finger made it, whether it is the second of a double tap, and whether it closed
//   something. ★One listener on the window, on the way down★: a control inside a row stops its own events, and a popup closes, and a name
//   field ends, on the mousedown of the press whose click comes after — so what was open is noted at the pointerdown.
// ★A finger here = the press by touch and the main pointer a finger★ (`pointer.ts`).

import type { SyntheticEvent } from 'react'

import { openLayers, type Layer } from './backLayers'
import { coarsePointer } from './pointer'

/** Android's double-tap timeout (`ViewConfiguration.getDoubleTapTimeout`). */
export const DOUBLE_TAP_MS = 300

const TEXT_FIELD = 'input, textarea, [contenteditable="true"]'

let touch = false
let layers: readonly Layer[] = []
/** The text field that had the focus when the press began. */
let field: Element | null = null
let tappedAt = -Infinity
let second = false

function onDown(e: PointerEvent): void {
  touch = e.pointerType === 'touch'
  layers = openLayers()
  field = document.activeElement?.matches(TEXT_FIELD) ? document.activeElement : null
}

function onClick(e: MouseEvent): void {
  if ((e as Partial<PointerEvent>).pointerType !== 'touch') return
  second = e.timeStamp - tappedAt < DOUBLE_TAP_MS
  tappedAt = e.timeStamp
}

/** Returns = stop. Once per page, before anything else listens to presses. */
export function installPresses(): () => void {
  window.addEventListener('pointerdown', onDown, true)
  window.addEventListener('click', onClick, true)
  return () => {
    window.removeEventListener('pointerdown', onDown, true)
    window.removeEventListener('click', onClick, true)
  }
}

/**
 * The latest press was a finger's. Asked by the events that do not say what made them: `dblclick`, `dragstart`, and `contextmenu` — its
 * `pointerType` is `touch` for a long press, but `mouse` when a selection handle is let go (WebView 124), which sends the page no press.
 */
export function fingerPress(): boolean {
  return touch && coarsePointer()
}

/** A finger made this click; one made with a key (Enter on a button) is no press. */
export function byFinger(e: SyntheticEvent): boolean {
  return (e.nativeEvent as Partial<PointerEvent>).pointerType === 'touch' && coarsePointer()
}

/** Marks text a long press selects instead of opening the menu around it. */
export const TOUCH_SELECTS = { 'data-touch-selects': '' } as const

/** Asked in a contextmenu a finger can make on text to read or to type in: the system's selection and its paste menu, not our menu. */
export function longPressSelects(e: SyntheticEvent): boolean {
  if (!fingerPress() || !(e.target instanceof Element)) return false
  return e.target.closest('[data-touch-selects], input, textarea') !== null
}

/** Asked in a tap's click: it is the second half of a double tap, wherever on the page the first one was. */
export function secondTap(): boolean {
  return second
}

/** Asked in a tap's click: its press closed a popup, or ended an edit whose field went with it. A field that stays (a search, the chat's input) is no edit that ends. */
export function pressDismissed(): boolean {
  const open = openLayers()
  return layers.some(layer => !open.includes(layer)) || field?.isConnected === false
}

/** Tests only: forget the last press. */
export function resetPressesForTest(): void {
  touch = false
  layers = []
  field = null
  tappedAt = -Infinity
  second = false
}
