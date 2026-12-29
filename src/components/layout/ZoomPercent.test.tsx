// The percentage after a zoom key (ADR-0589): how long it shows, and that it is in nobody's way. When it shows: `commands/zoomCommands.test.ts`.

import { act, cleanup, render, screen } from '@testing-library/react'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'

import { useZoomPercentStore } from '../../store/zoomPercentStore'
import { ZoomPercent } from './ZoomPercent'

const box = () => screen.getByRole('status')
const show = (percent: number) => act(() => useZoomPercentStore.getState().show(percent))
const wait = (ms: number) => act(() => void vi.advanceTimersByTime(ms))

beforeEach(() => {
  vi.useFakeTimers({ toFake: ['setTimeout', 'clearTimeout'] })
  useZoomPercentStore.setState({ shown: null })
})
afterEach(() => {
  cleanup()
  vi.useRealTimers()
})

describe('ZoomPercent', () => {
  it('shows the percentage alone for 1.5 s', () => {
    render(<ZoomPercent />)
    expect(box().childElementCount).toBe(0)
    show(120)
    expect(box().textContent).toBe('120%')
    wait(1499)
    expect(box().textContent).toBe('120%')
    wait(1)
    expect(box().childElementCount).toBe(0)
  })

  it('a further change, also to the same number, puts its number into the one box and starts the time again', () => {
    render(<ZoomPercent />)
    show(120)
    wait(1000)
    show(144)
    expect([box().childElementCount, box().textContent]).toEqual([1, '144%'])
    wait(1000)
    show(144)
    wait(1499)
    expect(box().textContent).toBe('144%')
    wait(1)
    expect(box().childElementCount).toBe(0)
  })

  it('takes no pointer and no focus', () => {
    render(
      <>
        <input data-testid="typed-in" />
        <ZoomPercent />
      </>,
    )
    const field = screen.getByTestId('typed-in')
    field.focus()
    show(120)
    expect(document.activeElement).toBe(field)
    // The class is the behaviour: jsdom hits no element by place.
    expect(box().classList.contains('pointer-events-none')).toBe(true)
    expect(box().querySelector('button, a, input, [tabindex], .pointer-events-auto')).toBeNull()
  })

  it('stands 20 px from the right edge and from the title row, or from the top without one, and higher where the window is too low for that', () => {
    render(<ZoomPercent />)
    expect([box().style.top, box().style.right]).toEqual(['min(var(--title-row-height, 0px) + 20px, 100vh - 42px)', '20px'])
  })
})
