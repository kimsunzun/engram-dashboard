import { fireEvent } from '@testing-library/react'
import { afterEach, beforeEach, expect, it, vi } from 'vitest'

import { installFingerDragOff } from './fingerDrag'
import { mainPointer } from './testing/finger' // Its `mainPointer` starts the page's press listener too.

const source = vi.fn()
let el: HTMLElement
let stop: () => void

beforeEach(() => {
  el = document.body.appendChild(document.createElement('div'))
  el.draggable = true
  el.addEventListener('dragstart', source)
  stop = installFingerDragOff()
})
afterEach(() => {
  stop()
  el.remove()
  vi.unstubAllGlobals()
  vi.clearAllMocks()
})

/** Whether the drag was let go on. */
const drags = (pointerType: string) => {
  fireEvent.pointerDown(el, { pointerType })
  return fireEvent.dragStart(el)
}

it('a finger starts no drag, and the source never hears of it', () => {
  mainPointer('finger')
  expect(drags('touch')).toBe(false)
  expect(source).not.toHaveBeenCalled()
})

it('a mouse beside the finger drags', () => {
  mainPointer('finger')
  expect(drags('mouse')).toBe(true)
  expect(source).toHaveBeenCalledTimes(1)
})

it('where the main pointer is a mouse, a finger drags too', () => {
  mainPointer('mouse')
  expect(drags('touch')).toBe(true)
  expect(source).toHaveBeenCalledTimes(1)
})
