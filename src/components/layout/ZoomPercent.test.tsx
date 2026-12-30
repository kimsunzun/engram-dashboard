// The box after a zoom (ADR-0595, ADR-0596): what it says and offers, how long it shows, and that it is in nobody's way. What brings it up:
//   `commands/zoomCommands.test.ts`. jsdom has no layout: that the box is one size, whole, and under the pointer can only be seen in a browser.

import { act, cleanup, fireEvent, render, screen } from '@testing-library/react'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'

const invoke = vi.hoisted(() => vi.fn(async (_cmd: string, _args?: unknown): Promise<unknown> => ({ percent: 110, default_percent: 100, changed: true })))
vi.mock('@tauri-apps/api/core', () => ({ invoke, Channel: class {} }))
vi.mock('@tauri-apps/api/event', () => ({ listen: vi.fn(async () => vi.fn()) }))
vi.mock('../../api/clientFactory', () => ({ agentClient: {} }))

const dialog = vi.hoisted(() => ({ open: false }))
vi.mock('../ui/modalStack', async importOriginal => ({ ...(await importOriginal<typeof import('../ui/modalStack')>()), modalOpen: () => dialog.open }))

// jsdom drops a length with `clamp()`, so the place is read where it is made.
vi.mock('./zoomBoxPlace', async importOriginal => {
  const real = await importOriginal<typeof import('./zoomBoxPlace')>()
  return { ...real, zoomBoxPlace: vi.fn(real.zoomBoxPlace) }
})

import { settingsClient } from '../../api/settingsClient'
import '../../commands/zoomCommands'
import { ZOOM_STEPS } from '../../commands/zoomSteps'
import { installZoomWheel } from '../../commands/zoomWheel'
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
  dialog.open = false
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

  /** Its `top` when it stands 20 px clear of what ends at `bottom` page px. */
  const clearOf = (bottom: number) => `clamp(0px, ${(bottom * percent + 2000) / 100}px, 100vh - 42px)`

  // At 400 % the title row reaches down to 160: a box that stayed at 60 would lie on the window's close button.
  it('is 20 px from the title row and the right edge at every step while the pointer has not been on it, and whole in a smaller window', () => {
    document.documentElement.style.setProperty(TITLE_ROW_HEIGHT_VAR, '40px')
    render(<ZoomPercent />)
    show()
    expect(standsAt().top).toBe('clamp(0px, 60px, 100vh - 42px)')
    for (const step of ZOOM_STEPS) {
      zoomTo(step)
      expect(standsAt(), `${step}%`).toEqual({ top: clearOf(40), right: 'clamp(0px, 20px, 100vw - 176px)' })
      const frame = place().firstElementChild as HTMLElement
      expect(frame.style.width).toBe('176px')
      expect(Number(frame.style.zoom) * (step / 100)).toBeCloseTo(1)
    }
    zoomTo(400)
    expect(standsAt().top).toBe('clamp(0px, 180px, 100vh - 42px)')
  })

  /** The box beside the notice layer, under a title row of 40; the answer sets where the bands end, in page px. */
  const withBands = () => {
    document.documentElement.style.setProperty(TITLE_ROW_HEIGHT_VAR, '40px')
    render(
      <>
        <NoticeOverlay>{null}</NoticeOverlay>
        <ZoomPercent />
      </>,
    )
    const bands = vi.spyOn(screen.getByTestId('notice-overlay'), 'getBoundingClientRect')
    return (bottom: number) => void bands.mockReturnValue({ bottom } as DOMRect)
  }

  // The box takes presses, and would keep a band's ✕ under it for as long as the pointer is there.
  it('goes down with the notices at every further step while the pointer has not been on it', () => {
    const endAt = withBands()
    endAt(75)
    show()
    expect(standsAt().top).toBe('clamp(0px, 95px, 100vh - 42px)')
    for (const step of [110, 125, 150, 175, 200]) {
      zoomTo(step)
      show()
      expect(standsAt().top, `${step}%`).toBe(clearOf(75))
    }
    expect(standsAt().top).toBe('clamp(0px, 170px, 100vh - 42px)')
    // The bands are gone at the next step.
    endAt(40)
    zoomTo(250)
    expect(standsAt().top).toBe('clamp(0px, 120px, 100vh - 42px)')
  })

  // A larger zoom leaves the page narrower, so a band can take a line more. The page may be laid out anew before or after the shell's word of the zoom.
  it('is clear of the notices as they are laid out now, whichever comes first, the layout or the zoom', () => {
    const endAt = withBands()
    endAt(75)
    show()
    zoomTo(200)
    endAt(95)
    fireEvent(window, new Event('resize'))
    expect(standsAt().top).toBe('clamp(0px, 210px, 100vh - 42px)')
    endAt(115)
    fireEvent(window, new Event('resize'))
    zoomTo(250)
    expect(standsAt().top).toBe('clamp(0px, 307.5px, 100vh - 42px)')
  })

  it('goes down no further once the pointer has come onto it', () => {
    const endAt = withBands()
    endAt(75)
    show()
    for (const step of [110, 125, 150]) zoomTo(step)
    vi.spyOn(place(), 'getBoundingClientRect').mockReturnValue({ left: 400, top: 88 } as DOMRect)
    fireEvent.pointerEnter(place())
    const there = { top: 'clamp(0px, 132px, 100vh - 42px)', left: 'clamp(0px, 600px, 100vw - 176px)' }
    expect(standsAt()).toEqual(there)
    for (const step of [175, 200, 400]) {
      zoomTo(step)
      show()
      expect(standsAt(), `${step}%`).toEqual(there)
    }
    fireEvent.pointerLeave(place())
    endAt(110)
    fireEvent(window, new Event('resize'))
    zoomTo(500)
    expect(standsAt()).toEqual(there)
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

  const turnWheel = (target: Element, ctrlKey = true) => {
    const e = new WheelEvent('wheel', { bubbles: true, cancelable: true, ctrlKey, deltaY: -100 })
    Object.defineProperty(e, 'wheelDeltaY', { value: 120 })
    return act(async () => void target.dispatchEvent(e))
  }
  const pressZoomKey = () => act(async () => void fireEvent.keyDown(document.body, { key: '=', code: 'Equal', ctrlKey: true }))
  /** Under a band that ends at 75, at 110 %, the pointer comes onto the box at 600, 132 in the window and presses [+] once. */
  const pressPlusUnderBand = async () => {
    withBands()(75)
    zoomTo(110)
    show()
    vi.spyOn(place(), 'getBoundingClientRect').mockReturnValue({ left: 600 / 1.1, top: 120 } as DOMRect)
    fireEvent.pointerEnter(place())
    await act(async () => void fireEvent.click(button('Zoom in')))
    zoomTo(125)
    expect(standsAt()).toEqual(PRESSED_AT)
  }
  const PRESSED_AT = { top: 'clamp(0px, 132px, 100vh - 42px)', left: 'clamp(0px, 600px, 100vw - 176px)' }

  // Else it lies on the band's ✕ for the 5 s after a press.
  it.each([
    ['the wheel', () => turnWheel(document.body)],
    ['a key', pressZoomKey],
  ])('is clear of the notices again when %s zooms after the pointer left it', async (_name, zoomBeside) => {
    await pressPlusUnderBand()
    fireEvent.pointerLeave(place())
    for (const step of [150, 175, 200]) {
      await zoomBeside()
      zoomTo(step)
      expect(standsAt(), `${step}%`).toEqual({ top: clearOf(75), right: 'clamp(0px, 20px, 100vw - 176px)' })
    }
  })

  // `zoomWheel.ts` stops the turn on the window, where the box listens too.
  it.each(['before', 'after'])('hears the wheel also when the window zoom is installed %s it', async order => {
    let dispose = order === 'before' ? installZoomWheel() : () => {}
    try {
      await pressPlusUnderBand()
      if (order === 'after') dispose = installZoomWheel()
      invoke.mockClear()
      fireEvent.pointerLeave(place())
      await turnWheel(document.body)
      expect(invoke.mock.calls).toEqual([['zoom_window', { step: 'in' }]])
      zoomTo(150)
      expect(standsAt().top).toBe(clearOf(75))
    } finally {
      dispose()
    }
  })

  it.each([
    ['over the reference graph', true, true, false],
    ['under a dialog', false, true, true],
    ['without Ctrl', false, false, false],
  ])('a turn of the wheel that zooms nothing leaves it: %s', async (_name, graph, ctrlKey, open) => {
    await pressPlusUnderBand()
    fireEvent.pointerLeave(place())
    dialog.open = open
    const target = document.body.appendChild(document.createElement('div'))
    if (graph) target.setAttribute('data-reference-graph', '')
    await turnWheel(target, ctrlKey)
    target.remove()
    zoomTo(150)
    expect(standsAt()).toEqual(PRESSED_AT)
  })

  // The browser says that the pointer left also when the box was drawn beside a pointer that rests.
  it('stays for the next press of its button after the pointer left it', async () => {
    await pressPlusUnderBand()
    for (const step of [150, 175]) {
      fireEvent.pointerLeave(place())
      await act(async () => void fireEvent.click(button('Zoom in')))
      zoomTo(step)
      expect(standsAt(), `${step}%`).toEqual(PRESSED_AT)
    }
  })

  it.each([
    ['the wheel', () => turnWheel(place())],
    ['a key', pressZoomKey],
  ])('stays when %s zooms with the pointer on it', async (_name, zoomOver) => {
    await pressPlusUnderBand()
    await zoomOver()
    zoomTo(150)
    expect(standsAt()).toEqual(PRESSED_AT)
  })

  it('reads the place of the window no longer than it shows', () => {
    pointAtBox()
    expect(vi.getTimerCount()).toBeGreaterThan(0)
    act(() => useZoomPercentStore.getState().hide())
    expect(vi.getTimerCount()).toBe(0)
  })
})
