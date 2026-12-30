// The box after a zoom (ADR-0595, ADR-0596): what it says and offers, how long it shows, and that it is in nobody's way. What brings it up:
//   `commands/zoomCommands.test.ts`. jsdom has no layout: that the box is one size, whole, and under the pointer can only be seen in a browser.

import { act, cleanup, fireEvent, render, screen } from '@testing-library/react'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'

const invoke = vi.hoisted(() => vi.fn(async (_cmd: string, _args?: unknown): Promise<unknown> => ({ percent: 110, default_percent: 100, changed: true })))
vi.mock('@tauri-apps/api/core', () => ({ invoke, Channel: class {} }))
vi.mock('@tauri-apps/api/event', () => ({ listen: vi.fn(async () => vi.fn()) }))
vi.mock('../../api/clientFactory', () => ({ agentClient: {} }))

// jsdom drops a length with `clamp()`, so the place is read where it is made.
vi.mock('./zoomBoxPlace', async importOriginal => {
  const real = await importOriginal<typeof import('./zoomBoxPlace')>()
  return { ...real, zoomBoxPlace: vi.fn(real.zoomBoxPlace) }
})

import { settingsClient } from '../../api/settingsClient'
import '../../commands/zoomCommands'
import { ZOOM_STEPS } from '../../commands/zoomSteps'
import { setLanguage } from '../../i18n'
import { useZoomPercentStore } from '../../store/zoomPercentStore'
import { TITLE_ROW_HEIGHT_VAR } from '../ui/modalStack'
import { windowFrame, type WindowFrame } from './dock/windowFrame'
import NoticeOverlay from './NoticeOverlay'
import { zoomBoxPlace } from './zoomBoxPlace'
import { ZoomPercent } from './ZoomPercent'

// The shell's two facts: the zoom of this window and the default one.
let percent = 100
let defaultZoom = '100'
const frameListeners = new Set<() => void>()
const settingListeners = new Set<() => void>()
const zoomTo = (value: number) =>
  act(() => {
    percent = value
    frameListeners.forEach(l => l())
  })
const defaultTo = (value: string) =>
  act(() => {
    defaultZoom = value
    settingListeners.forEach(l => l())
  })

const region = () => screen.getByRole('status')
const place = () => region().firstElementChild as HTMLElement
const label = () => region().querySelector('span')?.textContent
const button = (name: string) => screen.getByRole('button', { name })
const off = (name: string) => button(name).getAttribute('aria-disabled') === 'true'
const show = () => act(() => useZoomPercentStore.getState().show())
const wait = (ms: number) => act(() => void vi.advanceTimersByTime(ms))
/** Shows until `ms` from now, and no longer. */
const goesAfter = (ms: number) => {
  wait(ms - 1)
  expect(region().childElementCount).toBe(1)
  wait(1)
  expect(region().childElementCount).toBe(0)
}

beforeEach(() => {
  vi.useFakeTimers({ toFake: ['setTimeout', 'clearTimeout', 'requestAnimationFrame', 'cancelAnimationFrame'] })
  percent = 100
  defaultZoom = '100'
  invoke.mockClear()
  vi.spyOn(windowFrame, 'current').mockImplementation(() => ({ zoom: percent / 100 }) as WindowFrame)
  vi.spyOn(windowFrame, 'subscribe').mockImplementation(l => (frameListeners.add(l), () => void frameListeners.delete(l)))
  vi.spyOn(settingsClient, 'get').mockImplementation(key => (key === 'zoom.default' ? defaultZoom : undefined))
  vi.spyOn(settingsClient, 'subscribe').mockImplementation(l => {
    const heard = () => l([])
    settingListeners.add(heard)
    return () => void settingListeners.delete(heard)
  })
  useZoomPercentStore.setState({ shown: null })
})
afterEach(() => {
  cleanup()
  vi.useRealTimers()
  vi.restoreAllMocks()
  vi.unstubAllGlobals()
  document.documentElement.style.removeProperty(TITLE_ROW_HEIGHT_VAR)
})

describe('what the box says', () => {
  it('is the percentage, minus, plus and Reset, in this order, for 1.5 s', () => {
    render(<ZoomPercent />)
    expect(region().childElementCount).toBe(0)
    zoomTo(110)
    show()
    expect(region().textContent).toBe('110%Reset')
    expect(screen.getAllByRole('button').map(b => b.getAttribute('aria-label') ?? b.textContent)).toEqual(['Zoom out', 'Zoom in', 'Reset'])
    goesAfter(1500)
  })

  it('has its words in Korean too', () => {
    act(() => setLanguage('ko'))
    try {
      render(<ZoomPercent />)
      show()
      expect(region().textContent).toBe('100%초기화') // hangul-ok: the Korean UI table
    } finally {
      act(() => setLanguage('en'))
    }
  })

  it('reads every step as its own percentage, and its buttons are off exactly at the ends and at the default', () => {
    render(<ZoomPercent />)
    for (const preset of [100, 67, 500]) {
      defaultTo(String(preset))
      for (const step of ZOOM_STEPS) {
        zoomTo(step)
        show()
        expect(label()).toBe(`${step}%`)
        expect([off('Zoom out'), off('Zoom in'), off('Reset')], `${step}%, default ${preset}%`).toEqual([step === 25, step === 500, step === preset])
      }
    }
  })

  it('follows a default zoom that changes while it shows', () => {
    render(<ZoomPercent />)
    zoomTo(125)
    show()
    expect(off('Reset')).toBe(false)
    defaultTo('125')
    expect(off('Reset')).toBe(true)
  })

  it("a person's further change starts the time again", () => {
    render(<ZoomPercent />)
    show()
    wait(1000)
    show()
    goesAfter(1500)
  })

  // ADR-0596 decision 4: an agent or the setting; no person's change comes with it.
  it('a change by another while it shows puts the new number in and starts the time again', () => {
    render(<ZoomPercent />)
    zoomTo(110)
    show()
    const box = place()
    wait(1400)
    zoomTo(150)
    expect(label()).toBe('150%')
    expect(place()).toBe(box)
    goesAfter(1500)
  })

  it('a change by another does not bring it up', () => {
    render(<ZoomPercent />)
    zoomTo(150)
    expect(region().childElementCount).toBe(0)
  })
})

describe('its buttons', () => {
  it.each([
    ['Zoom out', 'out'],
    ['Zoom in', 'in'],
    ['Reset', 'reset'],
  ])('%s does what its key does, and the box then shows for 5 s', async (name, step) => {
    render(<ZoomPercent />)
    zoomTo(110)
    show()
    wait(1000)
    await act(async () => void fireEvent.click(button(name)))
    expect(invoke.mock.calls).toEqual([['zoom_window', { step }]])
    goesAfter(5000)
  })

  it('a button that is off does nothing', async () => {
    render(<ZoomPercent />)
    show()
    await act(async () => void fireEvent.click(button('Reset')))
    expect(invoke).not.toHaveBeenCalled()
  })

  it('the pointer on it holds it, and leaving starts the time in full', () => {
    render(<ZoomPercent />)
    show()
    wait(1000)
    fireEvent.pointerEnter(place())
    wait(60_000)
    zoomTo(125)
    wait(60_000)
    expect(label()).toBe('125%')
    fireEvent.pointerLeave(place())
    goesAfter(1500)
  })
})

describe("it is in nobody's way", () => {
  const withFields = () => {
    render(
      <>
        <input data-testid="typed-in" />
        <div className="xterm">
          <textarea data-testid="terminal" />
        </div>
        <div data-testid="page" tabIndex={-1} />
        <ZoomPercent />
      </>,
    )
    return { field: screen.getByTestId('typed-in'), terminal: screen.getByTestId('terminal'), page: screen.getByTestId('page') }
  }

  it('takes no focus: not as it comes, not by Tab, not by a press', () => {
    const { terminal } = withFields()
    terminal.focus()
    show()
    expect(document.activeElement).toBe(terminal)
    expect(screen.getAllByRole('button').map(b => b.tabIndex)).toEqual([-1, -1, -1])
    // A browser moves the focus as the default of the mouse press.
    expect(fireEvent.mouseDown(button('Zoom in'))).toBe(false)
    expect(fireEvent.mouseDown(place())).toBe(false)
  })

  it('a press beside it closes it and reaches what it was meant for; one on it does not close it', () => {
    const { page } = withFields()
    const pressed = vi.fn()
    page.addEventListener('pointerdown', pressed)
    show()
    fireEvent.pointerDown(button('Zoom in'))
    fireEvent.pointerDown(place())
    expect(region().childElementCount).toBe(1)
    expect(fireEvent.pointerDown(page)).toBe(true)
    expect(pressed).toHaveBeenCalledTimes(1)
    expect(region().childElementCount).toBe(0)
  })

  it.each([
    ['a letter in a field', 'field', { key: 'a', code: 'KeyA' }],
    ['a letter in a terminal', 'terminal', { key: 'a', code: 'KeyA' }],
    ['Esc in a terminal', 'terminal', { key: 'Escape', code: 'Escape' }],
    ['Esc on the page', 'page', { key: 'Escape', code: 'Escape' }],
  ] as const)('%s closes it and gets there', (_name, on, key) => {
    const target = withFields()[on]
    const typed = vi.fn()
    target.addEventListener('keydown', typed)
    show()
    expect(fireEvent.keyDown(target, key)).toBe(true)
    expect(typed).toHaveBeenCalledTimes(1)
    expect(region().childElementCount).toBe(0)
  })

  it.each([
    ['Ctrl on its way to a zoom key', 'terminal', { key: 'Control', code: 'ControlLeft', ctrlKey: true }],
    ['a zoom key', 'terminal', { key: '=', code: 'Equal', ctrlKey: true }],
    ['a key that types nothing', 'page', { key: 'ArrowDown', code: 'ArrowDown' }],
  ] as const)('%s leaves it', (_name, on, key) => {
    const target = withFields()[on]
    show()
    fireEvent.keyDown(target, key)
    expect(region().childElementCount).toBe(1)
  })
})

describe('its place', () => {
  /** The box's place now, its lengths in window px. */
  const standsAt = () => {
    const { results } = vi.mocked(zoomBoxPlace).mock
    const place = results[results.length - 1].value as Record<string, string>
    const inWindowPx = (value: string) => value.replace(/([\d.]+)px/g, (_, n: string) => `${Math.round(Number(n) * percent) / 100}px`)
    return Object.fromEntries(Object.entries(place).map(([side, value]) => [side, inWindowPx(value)]))
  }

  it('is 20 px from the title row and the right edge, whole in a smaller window, and the same at every step', () => {
    document.documentElement.style.setProperty(TITLE_ROW_HEIGHT_VAR, '40px')
    render(<ZoomPercent />)
    zoomTo(110)
    show()
    for (const step of ZOOM_STEPS) {
      zoomTo(step)
      expect(standsAt(), `${step}%`).toEqual({ top: 'clamp(0px, 64px, 100vh - 42px)', right: 'clamp(0px, 20px, 100vw - 176px)' })
      const frame = place().firstElementChild as HTMLElement
      expect(frame.style.width).toBe('176px')
      expect(Number(frame.style.zoom) * (step / 100)).toBeCloseTo(1)
    }
  })

  // The box takes presses, and would keep a band's ✕ under it for as long as the pointer is there.
  it('is 20 px under the notices while there are any, and stays there when they change', () => {
    document.documentElement.style.setProperty(TITLE_ROW_HEIGHT_VAR, '40px')
    render(
      <>
        <NoticeOverlay>{null}</NoticeOverlay>
        <ZoomPercent />
      </>,
    )
    const bands = vi.spyOn(screen.getByTestId('notice-overlay'), 'getBoundingClientRect')
    const endAt = (bottom: number) => bands.mockReturnValue({ bottom } as DOMRect)
    const box = () => {
      show()
      return standsAt().top
    }
    // Two bands under the title row.
    endAt(110)
    zoomTo(150)
    expect(box()).toBe('clamp(0px, 185px, 100vh - 42px)')
    endAt(40)
    expect(box()).toBe('clamp(0px, 185px, 100vh - 42px)')
    act(() => useZoomPercentStore.getState().hide())
    expect(box()).toBe('clamp(0px, 80px, 100vh - 42px)')
  })

  /** The shell moves the window there; the page gets no event for it. */
  const moveWindow = (x: number, y: number) => {
    vi.stubGlobal('screenX', x)
    vi.stubGlobal('screenY', y)
  }
  /** At 200 %, in a window at 1000, 300 on the screen, the pointer comes onto the box at 804, 60 in the window. */
  const pointAtBox = () => {
    moveWindow(1000, 300)
    render(<ZoomPercent />)
    zoomTo(200)
    show()
    const rect = vi.spyOn(place(), 'getBoundingClientRect').mockReturnValue({ left: 402, top: 30 } as DOMRect)
    fireEvent.pointerEnter(place())
    return rect
  }

  // The window can grow to the right with its minimum size.
  it('keeps its left side once the pointer is on it', () => {
    const rect = pointAtBox()
    fireEvent.pointerLeave(place())
    rect.mockReturnValue({ left: 7, top: 7 } as DOMRect)
    fireEvent.pointerEnter(place())
    for (const step of ZOOM_STEPS) {
      zoomTo(step)
      expect(standsAt(), `${step}%`).toEqual({ top: 'clamp(0px, 60px, 100vh - 42px)', left: 'clamp(0px, 804px, 100vw - 176px)' })
    }
  })

  // An ordinary window at the right edge of the screen moves left as it widens; a settings window at the lower edge moves up as it grows.
  it.each([
    ['sideways', 800, 300, { top: 'clamp(0px, 60px, 100vh - 42px)', left: 'clamp(0px, 1004px, 100vw - 176px)' }],
    ['upwards', 1000, 244, { top: 'clamp(0px, 116px, 100vh - 42px)', left: 'clamp(0px, 804px, 100vw - 176px)' }],
  ])('stays under the pointer when a larger zoom moves the window %s', (_name, x, y, there) => {
    pointAtBox()
    zoomTo(250)
    moveWindow(x, y)
    act(() => vi.advanceTimersToNextFrame())
    expect(standsAt()).toEqual(there)
  })

  // A finger is off the box between two presses.
  it('stays where it was pressed also when the window moves after the pointer left it', () => {
    pointAtBox()
    fireEvent.pointerLeave(place())
    moveWindow(800, 244)
    zoomTo(250)
    act(() => vi.advanceTimersToNextFrame())
    expect(standsAt()).toEqual({ top: 'clamp(0px, 116px, 100vh - 42px)', left: 'clamp(0px, 1004px, 100vw - 176px)' })
  })

  it('reads the place of the window no longer than it shows', () => {
    pointAtBox()
    expect(vi.getTimerCount()).toBeGreaterThan(0)
    act(() => useZoomPercentStore.getState().hide())
    expect(vi.getTimerCount()).toBe(0)
  })
})
