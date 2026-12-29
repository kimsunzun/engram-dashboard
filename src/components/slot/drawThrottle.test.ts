import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'

import { DrawThrottle, QUIET_MS } from './drawThrottle'

let publish: ReturnType<typeof vi.fn<() => void>>
let throttle: DrawThrottle

beforeEach(() => {
  vi.useFakeTimers()
  publish = vi.fn<() => void>()
  throttle = new DrawThrottle(publish)
})

afterEach(() => {
  vi.useRealTimers()
  vi.restoreAllMocks()
})

describe('DrawThrottle', () => {
  it('publishes the first change at once, and again the first one after a quiet time in which nothing waited', () => {
    throttle.changed()
    expect(publish).toHaveBeenCalledTimes(1)
    throttle.drawn()

    vi.advanceTimersByTime(QUIET_MS)
    expect(publish).toHaveBeenCalledTimes(1)
    throttle.changed()
    expect(publish).toHaveBeenCalledTimes(2)
  })

  it('publishes the changes of one quiet time once, at its end, and that opens the next', () => {
    throttle.changed()
    throttle.drawn()
    for (let i = 0; i < 5; i++) throttle.changed()
    vi.advanceTimersByTime(QUIET_MS - 1)
    expect(publish).toHaveBeenCalledTimes(1)
    vi.advanceTimersByTime(1)
    expect(publish).toHaveBeenCalledTimes(2)

    throttle.changed()
    expect(publish).toHaveBeenCalledTimes(2)
  })

  it('counts the quiet time from the commit', () => {
    throttle.changed()
    vi.advanceTimersByTime(QUIET_MS - 10)
    throttle.drawn()
    throttle.changed()
    vi.advanceTimersByTime(QUIET_MS - 1)
    expect(publish).toHaveBeenCalledTimes(1)
    vi.advanceTimersByTime(1)
    expect(publish).toHaveBeenCalledTimes(2)
  })

  it('counts from the commit also when that comes after the time counted from the publish', () => {
    throttle.changed()
    vi.advanceTimersByTime(QUIET_MS)
    throttle.drawn()
    throttle.changed()
    expect(publish).toHaveBeenCalledTimes(1)
  })

  it('does not count a commit that is not of a publish', () => {
    throttle.drawn()
    throttle.changed()
    expect(publish).toHaveBeenCalledTimes(1)
    throttle.drawn()

    throttle.changed()
    vi.advanceTimersByTime(QUIET_MS - 1)
    throttle.drawn()
    vi.advanceTimersByTime(1)
    expect(publish).toHaveBeenCalledTimes(2)
  })

  it('a publish that causes no commit blocks no longer than the quiet time', () => {
    throttle.changed()
    throttle.changed()
    expect(publish).toHaveBeenCalledTimes(1)
    vi.advanceTimersByTime(QUIET_MS)
    expect(publish).toHaveBeenCalledTimes(2)
  })

  it('publishes a change that comes when the time is over and the timer is late', () => {
    throttle.changed()
    throttle.drawn()
    const end = performance.now() + QUIET_MS
    vi.spyOn(performance, 'now').mockReturnValue(end)
    throttle.changed()
    expect(publish).toHaveBeenCalledTimes(2)
  })

  it('flush publishes what waits, and nothing when nothing waits', () => {
    throttle.flush()
    expect(publish).not.toHaveBeenCalled()

    throttle.changed()
    throttle.drawn()
    throttle.flush()
    expect(publish).toHaveBeenCalledTimes(1)
    throttle.changed()
    throttle.flush()
    expect(publish).toHaveBeenCalledTimes(2)
  })

  it('defer waits for the end of a quiet time — it opens one, and leaves an open one as it is', () => {
    throttle.defer()
    expect(publish).not.toHaveBeenCalled()
    vi.advanceTimersByTime(QUIET_MS - 1)
    throttle.defer()
    expect(publish).not.toHaveBeenCalled()
    vi.advanceTimersByTime(1)
    expect(publish).toHaveBeenCalledTimes(1)

    vi.advanceTimersByTime(QUIET_MS)
    throttle.defer()
    throttle.flush()
    expect(publish).toHaveBeenCalledTimes(2)
  })

  it('drop forgets what waits, leaves no timer, and the next change is published at once', () => {
    throttle.changed()
    throttle.drawn()
    throttle.changed()
    throttle.drop()
    expect(vi.getTimerCount()).toBe(0)
    throttle.flush()
    expect(publish).toHaveBeenCalledTimes(1)

    throttle.changed()
    expect(publish).toHaveBeenCalledTimes(2)
  })
})
