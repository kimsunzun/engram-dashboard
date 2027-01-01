import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'

import { createTouchReporter, createViewReporter, showSteps, VIEW_REPORT_MS, WHEEL_BURST_MS } from './showChannel'

beforeEach(() => {
  vi.useFakeTimers()
  vi.setSystemTime(1_000_000)
})

afterEach(() => {
  vi.useRealTimers()
})

/** What the shell keeps (`touch_graph_viewer`): the report with the latest happened-at time, ties to the later arrival. */
function lastTouched(reports: { slot: string; at: number }[]): string | null {
  let best: { slot: string; at: number } | null = null
  for (const r of reports) if (best === null || r.at >= best.at) best = r
  return best?.slot ?? null
}

describe('createTouchReporter', () => {
  it('reports every pointer-down at once, with its time', () => {
    const report = vi.fn()
    const touches = createTouchReporter(report)
    touches.pointerDown()
    vi.advanceTimersByTime(10)
    touches.pointerDown()
    expect(report.mock.calls).toEqual([[1_000_000], [1_000_010]])
  })

  it("reports a wheel burst's first event at once and its last when the burst's second is over", () => {
    const report = vi.fn()
    const touches = createTouchReporter(report)
    touches.wheel()
    expect(report.mock.calls).toEqual([[1_000_000]])
    vi.advanceTimersByTime(200)
    touches.wheel()
    vi.advanceTimersByTime(300)
    touches.wheel()
    expect(report).toHaveBeenCalledTimes(1)
    vi.advanceTimersByTime(WHEEL_BURST_MS - 500)
    expect(report.mock.calls).toEqual([[1_000_000], [1_000_500]])
    // A single-event burst has no trailing report.
    touches.wheel()
    vi.advanceTimersByTime(WHEEL_BURST_MS)
    expect(report.mock.calls).toEqual([[1_000_000], [1_000_500], [1_001_000]])
  })

  it('A → B → A by wheel alone within one second ends on A', () => {
    const reports: { slot: string; at: number }[] = []
    const a = createTouchReporter(at => reports.push({ slot: 'A', at }))
    const b = createTouchReporter(at => reports.push({ slot: 'B', at }))
    a.wheel()
    vi.advanceTimersByTime(300)
    b.wheel()
    vi.advanceTimersByTime(300)
    a.wheel()
    expect(lastTouched(reports)).toBe('B') // A's last wheel is still held
    vi.advanceTimersByTime(WHEEL_BURST_MS)
    expect(lastTouched(reports)).toBe('A')
  })

  it("a delayed trailing wheel report does not win over a later click — it carries its own event's time", () => {
    const reports: { slot: string; at: number }[] = []
    const a = createTouchReporter(at => reports.push({ slot: 'A', at }))
    const b = createTouchReporter(at => reports.push({ slot: 'B', at }))
    a.wheel()
    vi.advanceTimersByTime(100)
    a.wheel() // happened at +100, reported at +1000
    vi.advanceTimersByTime(400)
    b.pointerDown() // happened and reported at +500
    vi.advanceTimersByTime(WHEEL_BURST_MS)
    expect(reports.map(r => r.slot)).toEqual(['A', 'B', 'A'])
    expect(lastTouched(reports)).toBe('B')
  })

  it('dispose drops a held trailing report', () => {
    const report = vi.fn()
    const touches = createTouchReporter(report)
    touches.wheel()
    touches.wheel()
    touches.dispose()
    vi.advanceTimersByTime(WHEEL_BURST_MS * 2)
    expect(report).toHaveBeenCalledTimes(1)
  })
})

describe('createViewReporter', () => {
  it('many changes make one report, after the first; a later change makes another', () => {
    const report = vi.fn()
    const views = createViewReporter(report)
    for (let i = 0; i < 5; i += 1) {
      views.changed()
      vi.advanceTimersByTime(VIEW_REPORT_MS / 10)
    }
    expect(report).not.toHaveBeenCalled()
    vi.advanceTimersByTime(VIEW_REPORT_MS)
    expect(report.mock.calls).toEqual([[null]])
    views.changed()
    vi.advanceTimersByTime(VIEW_REPORT_MS)
    expect(report).toHaveBeenCalledTimes(2)
  })

  it('a request that is done is reported by itself, and named in every report after it', () => {
    const report = vi.fn()
    const views = createViewReporter(report)
    views.applied(4)
    vi.advanceTimersByTime(VIEW_REPORT_MS)
    views.changed()
    vi.advanceTimersByTime(VIEW_REPORT_MS)
    expect(report.mock.calls).toEqual([[4], [4]])
  })

  it('flush sends what waits, once, and nothing when nothing waits', () => {
    const report = vi.fn()
    const views = createViewReporter(report)
    views.flush()
    expect(report).not.toHaveBeenCalled()
    views.changed()
    views.flush()
    vi.advanceTimersByTime(VIEW_REPORT_MS * 2)
    expect(report).toHaveBeenCalledTimes(1)
  })
})

describe('showSteps', () => {
  it('search first, then the node, then the fit', () => {
    expect(showSteps({ target: { node: 'n', mode: 'focus' }, search: 'x', fit: true })).toEqual([
      { kind: 'search', query: 'x' },
      { kind: 'focus', node: 'n' },
      { kind: 'fit' },
    ])
    expect(showSteps({ target: { node: 'n', mode: 'select' }, search: null, fit: false })).toEqual([{ kind: 'select', node: 'n' }])
    expect(showSteps({ target: null, search: '', fit: false })).toEqual([{ kind: 'search', query: '' }])
  })
})
