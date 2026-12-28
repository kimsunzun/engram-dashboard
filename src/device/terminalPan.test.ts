import type { Terminal } from '@xterm/xterm'
import { afterEach, beforeEach, describe, expect, it } from 'vitest'

import { panTerminal } from './terminalPan'

const ROW = 10

/** A scroller with `over` px above the shown part at most, and a terminal of 100 older rows, both at the newest end. */
function setup(over: number) {
  const scroller = document.body.appendChild(document.createElement('div'))
  let top = over
  Object.defineProperty(scroller, 'scrollTop', { get: () => top, set: (v: number) => (top = Math.min(over, Math.max(0, v))) })
  const active = { baseY: 100, viewportY: 100 }
  const terminal = {
    buffer: { active },
    scrollLines: (n: number) => (active.viewportY = Math.min(active.baseY, Math.max(0, active.viewportY + n))),
  } as unknown as Terminal
  const stop = panTerminal(scroller, terminal, () => ROW)
  const send = (type: string, y: number, init: PointerEventInit = {}) =>
    scroller.dispatchEvent(new PointerEvent(type, { pointerId: 1, pointerType: 'touch', isPrimary: true, clientY: y, ...init }))
  return { active, stop, send, top: () => top }
}

describe('panTerminal', () => {
  let made: ReturnType<typeof setup>
  beforeEach(() => {
    made = setup(25)
  })
  afterEach(() => {
    made.stop()
    document.body.replaceChildren()
  })

  it('a finger that goes down moves the slot first, then the older output, and back the other way round', () => {
    const { send, active, top } = made
    send('pointerdown', 0)
    send('pointermove', 20)
    expect([top(), active.viewportY]).toEqual([5, 100])
    send('pointermove', 60) // 5 px to the slot, 35 to the output
    expect([top(), active.viewportY]).toEqual([0, 97])
    send('pointermove', 90) // the half row before counts
    expect(active.viewportY).toBe(94)
    send('pointermove', 20) // 65 px were given to the output, so 5 are left for the slot
    expect([top(), active.viewportY]).toEqual([5, 100])
  })

  it('small moves add up to a row', () => {
    const { send, active } = made
    send('pointerdown', 0)
    send('pointermove', 25)
    for (let y = 28; y <= 34; y += 3) send('pointermove', y)
    expect(active.viewportY).toBe(100)
    send('pointermove', 36)
    expect(active.viewportY).toBe(99)
  })

  it('takes one finger only: no mouse, no second finger, nothing after the end or the browser took the gesture', () => {
    const { send, active, top } = made
    send('pointerdown', 0, { pointerType: 'mouse' })
    send('pointermove', 100, { pointerType: 'mouse' })
    send('pointerdown', 0, { pointerId: 2, isPrimary: false })
    send('pointermove', 100, { pointerId: 2, isPrimary: false })
    for (const over of ['pointerup', 'pointercancel']) {
      send('pointerdown', 0)
      send(over, 0)
      send('pointermove', 100)
    }
    expect([top(), active.viewportY]).toEqual([25, 100])
  })
})
