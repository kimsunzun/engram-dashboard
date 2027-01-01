// TimeText — a time in words that draws itself anew (ADR-0608): by the unit it shows, on the right clock, with no timer left behind.

import { act, cleanup, render } from '@testing-library/react'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'

import { TabShownContext } from './tabShown'
import { TimeText } from './TimeText'

const NOW = new Date(2027, 0, 1, 12, 0).getTime()
const MINUTE = 60_000
const HOUR = 60 * MINUTE

const text = () => document.body.textContent
/** Minute by minute: a draw signs its words up for the next change only when it is done. */
function pass(ms: number) {
  for (let left = ms; left > 0; left -= MINUTE) act(() => void vi.advanceTimersByTime(Math.min(left, MINUTE)))
}

beforeEach(() => void vi.useFakeTimers({ now: NOW }))
afterEach(() => {
  cleanup()
  vi.useRealTimers()
})

describe('TimeText', () => {
  it('elapsed: seconds, minutes, hours and days go on by themselves', () => {
    render(<TimeText type="elapsed" at={NOW} length="long" />)
    expect(text()).toBe('0 seconds ago')
    act(() => void vi.advanceTimersByTime(1000))
    expect(text()).toBe('1 second ago')
    pass(58_000)
    act(() => void vi.advanceTimersByTime(999))
    expect(text()).toBe('59 seconds ago')
    act(() => void vi.advanceTimersByTime(1))
    expect(text()).toBe('1 minute ago')
    pass(59 * MINUTE)
    expect(text()).toBe('1 hour ago')
    pass(23 * HOUR)
    expect(text()).toBe('1 day ago')
    expect(vi.getTimerCount()).toBe(1)
  })

  it('remaining goes down to its last minute, and then needs no timer', () => {
    render(<TimeText type="remaining" at={NOW + 2 * MINUTE + 500} length="short" units={2} />)
    expect(text()).toBe('in 3m')
    act(() => void vi.advanceTimersByTime(500))
    expect(text()).toBe('in 2m')
    pass(MINUTE)
    expect(text()).toBe('in 1m')
    expect(vi.getTimerCount()).toBe(0)
  })

  it('a clock loses its date when that day comes; one that always has it runs no timer', () => {
    const view = render(<TimeText type="clock" at={NOW + 24 * HOUR} />)
    expect(text()).toBe('1/2 12:00')
    pass(12 * HOUR - 1)
    expect(text()).toBe('1/2 12:00')
    act(() => void vi.advanceTimersByTime(1))
    expect(text()).toBe('12:00')
    view.rerender(<TimeText type="clock" at={NOW} date="full" />)
    expect(vi.getTimerCount()).toBe(0)
  })

  it('`steady`: a change of the PC clock does not move the words', () => {
    render(<TimeText type="duration" at={performance.now()} secondsOnly steady />)
    act(() => void vi.advanceTimersByTime(3000))
    expect(text()).toBe('3s')
    vi.setSystemTime(NOW - HOUR)
    act(() => void vi.advanceTimersByTime(1000))
    expect(text()).toBe('4s')
    vi.setSystemTime(NOW + HOUR)
    act(() => void vi.advanceTimersByTime(1000))
    expect(text()).toBe('5s')
  })

  it('a PC clock set back does not hold the next draw back, whatever the words wait for', () => {
    render(
      <>
        <p><TimeText type="elapsed" at={NOW - 4 * HOUR} length="long" /></p>
        <p><TimeText type="remaining" at={NOW + 10 * MINUTE} length="short" units={2} /></p>
      </>,
    )
    const texts = () => [...document.querySelectorAll('p')].map(p => p.textContent)
    expect(texts()).toEqual(['4 hours ago', 'in 10m'])
    vi.setSystemTime(NOW - 3 * HOUR)
    pass(MINUTE)
    expect(texts()).toEqual(['4 hours ago', 'in 3h 9m'])
    pass(59 * MINUTE)
    expect(texts()).toEqual(['2 hours ago', 'in 2h 10m'])
  })

  it('hands its words to `children`, anew each time', () => {
    render(
      <TimeText type="elapsed" at={NOW} length="short">
        {when => <b title={when}>Seen {when}.</b>}
      </TimeText>,
    )
    act(() => void vi.advanceTimersByTime(2000))
    expect(document.querySelector('b')!.title).toBe('2s ago')
    expect(text()).toBe('Seen 2s ago.')
  })

  it('no timer in a tab that is not shown, nor after it has gone', () => {
    const tab = (shown: boolean) => (
      <TabShownContext value={shown}>
        <TimeText type="elapsed" at={NOW} length="long" />
      </TabShownContext>
    )
    const view = render(tab(true))
    expect(vi.getTimerCount()).toBe(1)
    view.rerender(tab(false))
    expect(vi.getTimerCount()).toBe(0)
    act(() => void vi.advanceTimersByTime(5000))
    view.rerender(tab(true))
    expect(text()).toBe('5 seconds ago')
    expect(vi.getTimerCount()).toBe(1)
    view.unmount()
    expect(vi.getTimerCount()).toBe(0)
  })
})
