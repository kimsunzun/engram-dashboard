// useNow — the one clock behind what a screen shows of time (ui-conventions C87), with the words of "… ago" on it: how often it draws them anew, by the unit
// they show; one timer for all of them; none for a tab that is not shown and none once the words have gone.

import { act, cleanup, render } from '@testing-library/react'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'

import { untilNextWords } from '../../lib/timeWords'
import { TabShownContext } from './tabShown'
import { useNow } from './useNow'

const NOW = Date.UTC(2027, 0, 1)
const drawn = new Map<string, number>()

function Words({ id, since }: { id: string; since: number | null }) {
  const now = useNow(at => (since === null ? Infinity : untilNextWords({ type: 'elapsed', at: since, length: 'long' }, at)))
  drawn.set(id, (drawn.get(id) ?? 0) + 1)
  return <p data-id={id}>{since === null ? '-' : Math.round((now - since) / 1000)}</p>
}
const age = (id: string) => document.querySelector(`[data-id="${id}"]`)!.textContent
/** Second by second: what is due within one act is drawn once. */
function pass(ms: number) {
  for (let left = ms; left > 0; left -= 1000) act(() => void vi.advanceTimersByTime(Math.min(left, 1000)))
}
/** How often each was drawn since the last call. */
function draws() {
  const counts = Object.fromEntries(drawn)
  drawn.clear()
  return counts
}

beforeEach(() => {
  vi.useFakeTimers({ now: NOW })
  drawn.clear()
})
afterEach(() => {
  cleanup()
  vi.useRealTimers()
})

describe('useNow', () => {
  it('by the second under a minute, by the minute under an hour, else by the hour — with one timer', () => {
    render(
      <>
        <Words id="seconds" since={NOW} />
        <Words id="minutes" since={NOW - 60_000} />
        <Words id="hours" since={NOW - 3_600_000} />
        <Words id="none" since={null} />
      </>,
    )
    draws()
    expect(vi.getTimerCount()).toBe(1)
    pass(30_000)
    expect(draws()).toEqual({ seconds: 30 })
    expect(age('seconds')).toBe('30')
    // A minute old now, so it is drawn by the minute.
    pass(30_000)
    expect(draws()).toEqual({ seconds: 30, minutes: 1 })
    pass(10 * 60_000)
    expect(draws()).toEqual({ seconds: 10, minutes: 10 })
    pass(3_600_000 - 11 * 60_000)
    expect(draws().hours).toBe(1)
    expect(vi.getTimerCount()).toBe(1)
  })

  it('draws at the moment its words change, whenever it came to the screen', () => {
    render(<Words id="a" since={NOW - 90_000} />)
    draws()
    pass(29_999)
    expect(draws()).toEqual({})
    pass(1)
    expect(draws()).toEqual({ a: 1 })
    expect(age('a')).toBe('120')
  })

  it('each is drawn within its own wait, however far the PC clock is set back meanwhile', () => {
    render(
      <>
        <Words id="seconds" since={NOW} />
        <Words id="minutes" since={NOW - 60_000} />
        <Words id="hours" since={NOW - 3_600_000} />
      </>,
    )
    draws()
    vi.setSystemTime(NOW - 3 * 3_600_000)
    pass(1000)
    expect(draws()).toEqual({ seconds: 1 })
    pass(59_000)
    expect(draws()).toMatchObject({ minutes: 1 })
    pass(3_600_000 - 60_000)
    expect(draws()).toMatchObject({ hours: 1 })
  })

  it('a time ahead of this clock is no reason to stop', () => {
    render(<Words id="a" since={NOW + 40 * 86_400_000} />)
    draws()
    pass(3_600_000)
    expect(draws()).toEqual({ a: 1 })
  })

  it('no timer while the tab is not shown, nor after the words have gone; shown again it is right at once', () => {
    const tab = (shown: boolean) => (
      <TabShownContext value={shown}>
        <Words id="a" since={NOW} />
      </TabShownContext>
    )
    const view = render(tab(true))
    view.rerender(tab(false))
    expect(vi.getTimerCount()).toBe(0)
    pass(5_000)
    expect(age('a')).toBe('0')
    view.rerender(tab(true))
    expect(age('a')).toBe('5')
    expect(vi.getTimerCount()).toBe(1)
    view.unmount()
    expect(vi.getTimerCount()).toBe(0)
  })
})
