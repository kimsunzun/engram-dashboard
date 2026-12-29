import { fireEvent } from '@testing-library/react'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'

import { watchPresses, type PressWatch } from './pressWatch'

describe('watchPresses', () => {
  const on = { onStart: vi.fn(), onClick: vi.fn(), onEnd: vi.fn() }
  let watch: PressWatch
  beforeEach(() => {
    vi.useFakeTimers()
    for (const spy of Object.values(on)) spy.mockClear()
    watch = watchPresses(on)
  })
  afterEach(() => {
    watch.stop()
    vi.useRealTimers()
  })
  const counts = () => [on.onStart, on.onClick, on.onEnd].map(spy => spy.mock.calls.length)
  const down = (pointerType = 'mouse') => fireEvent.pointerDown(document.body, { pointerType, buttons: 1 })

  it('ends in a task after the click, whatever stops the click on its way; `onClick` comes before what was pressed hears it', () => {
    const heard: string[] = []
    on.onClick.mockImplementationOnce(() => heard.push('watch'))
    const stop = (e: Event) => {
      heard.push('button')
      e.stopPropagation()
    }
    document.body.addEventListener('click', stop, { once: true })
    down()
    fireEvent.mouseDown(document.body)
    expect(counts()).toEqual([1, 0, 0])
    fireEvent.pointerUp(document.body)
    fireEvent.click(document.body)
    expect(heard).toEqual(['watch', 'button'])
    expect(counts()).toEqual([1, 1, 0])
    vi.runAllTimers()
    expect(counts()).toEqual([1, 1, 1])
  })

  it("a finger's tap whose mouse events come a task after the finger was lifted is two presses", () => {
    down('touch')
    fireEvent.pointerUp(document.body, { pointerType: 'touch' })
    vi.runAllTimers()
    expect(counts()).toEqual([1, 0, 1])
    fireEvent.mouseDown(document.body)
    fireEvent.mouseUp(document.body)
    fireEvent.click(document.body)
    vi.runAllTimers()
    expect(counts()).toEqual([2, 1, 2])
  })

  it('a click no pointer made is no press', () => {
    fireEvent.click(document.body)
    vi.runAllTimers()
    expect(counts()).toEqual([0, 0, 0])
  })

  it('idle waits for the press under way, and for one that began before it could answer; at once when there is none, and when it stops', async () => {
    const idle = vi.fn()
    await watch.idle().then(idle)
    expect(idle).toHaveBeenCalledTimes(1)
    down()
    const waiting = watch.idle().then(idle)
    // The first one's release was missed: the next press ends it.
    down()
    await Promise.resolve()
    await Promise.resolve()
    expect(counts()).toEqual([2, 0, 1])
    expect(idle).toHaveBeenCalledTimes(1)
    fireEvent.click(document.body)
    vi.runAllTimers()
    await waiting
    expect(idle).toHaveBeenCalledTimes(2)
    down()
    const stopped = watch.idle()
    watch.stop()
    await stopped
  })
})
