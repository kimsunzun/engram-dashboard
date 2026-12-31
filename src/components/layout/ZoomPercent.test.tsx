// The box after a zoom (ADR-0595, ADR-0596, ADR-0601): what it says and offers, how long it shows, where it stands, and that it is in nobody's way. What
//   brings it up: `commands/zoomCommands.test.ts`. jsdom has no layout: that the box is one size, whole, and under the pointer can only be seen in a browser.

import { act, cleanup, fireEvent, render, screen } from '@testing-library/react'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'

const invoke = vi.hoisted(() => vi.fn(async (_cmd: string, _args?: unknown): Promise<unknown> => ({ percent: 110, default_percent: 100, changed: true })))
vi.mock('@tauri-apps/api/core', () => ({ invoke, Channel: class {} }))
vi.mock('@tauri-apps/api/event', () => ({ listen: vi.fn(async () => vi.fn()) }))
vi.mock('../../api/clientFactory', () => ({ agentClient: {} }))

// The reports of the window's minimum size: until they are done the shell may still widen the window.
const reports = vi.hoisted(() => ({ settled: Promise.resolve() }))
vi.mock('./titleRow/minSizeReport', async importOriginal => ({ ...(await importOriginal<typeof import('./titleRow/minSizeReport')>()), minWindowSizeSettled: () => reports.settled }))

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

/** This window's width in window px, whatever its zoom. */
const WINDOW_WIDTH = 1000

// The shell's two facts: the zoom of this window and the default one.
let percent = 100
let defaultZoom = '100'
const frameListeners = new Set<() => void>()
const settingListeners = new Set<() => void>()
const zoomTo = (value: number) =>
  act(() => {
    percent = value
    layOut(WINDOW_WIDTH)
    frameListeners.forEach(l => l())
  })
/** The screen's: device px per window px. */
const SCALE = 1.25
/** The zoom the page is laid out at. The shell's word of it can come before or after. */
let pageZoom = 100
/** The page of a window that wide is laid out at `zoom`. */
const layOut = (width: number, zoom = percent, scale = SCALE) => {
  pageZoom = zoom
  vi.stubGlobal('innerWidth', (width * 100) / zoom)
  vi.stubGlobal('devicePixelRatio', (scale * zoom) / 100)
}
/** Who waits for `devicePixelRatio` to leave the value it has. */
const ratioListeners = new Set<() => void>()
const tellRatio = () => act(() => [...ratioListeners].forEach(l => l()))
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
// Not the fake clock's: that would take 16 ms a frame off the time the box shows.
const frames = new Map<number, () => void>()
let lastFrame = 0
/** Runs what waits for the next frame, up to where the browser paints it: what React would draw later is not drawn, as it is with `act`. */
const paint = () => {
  const due = [...frames.values()]
  frames.clear()
  vi.stubGlobal('IS_REACT_ACT_ENVIRONMENT', false)
  due.forEach(run => run())
  vi.stubGlobal('IS_REACT_ACT_ENVIRONMENT', true)
}
const nextFrame = async () => {
  paint()
  await act(async () => {})
}
/** More than the box needs to take a place. */
const someFrames = async () => {
  for (let i = 0; i < 4; i++) await nextFrame()
}
/** A person's zoom: the box is asked for, and is not up yet. */
const ask = () => act(async () => useZoomPercentStore.getState().show())
const show = async () => {
  await ask()
  await nextFrame()
  await nextFrame()
}
const wait = (ms: number) => act(() => void vi.advanceTimersByTime(ms))
/** Shows until `ms` from now, and no longer. */
const goesAfter = (ms: number) => {
  wait(ms - 1)
  expect(region().childElementCount).toBe(1)
  wait(1)
  expect(region().childElementCount).toBe(0)
}

beforeEach(() => {
  vi.useFakeTimers({ toFake: ['setTimeout', 'clearTimeout'] })
  frames.clear()
  vi.stubGlobal('requestAnimationFrame', (run: () => void) => (frames.set(++lastFrame, run), lastFrame))
  vi.stubGlobal('cancelAnimationFrame', (id: number) => void frames.delete(id))
  ratioListeners.clear()
  vi.stubGlobal('matchMedia', (query: string) => ({
    addEventListener: (_: string, l: () => void) => void (query === `(resolution: ${window.devicePixelRatio}dppx)` && ratioListeners.add(l)),
    removeEventListener: (_: string, l: () => void) => void ratioListeners.delete(l),
  }))
  reports.settled = Promise.resolve()
  percent = 100
  defaultZoom = '100'
  layOut(WINDOW_WIDTH)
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
  it('is the percentage, minus, plus and Reset, in this order, for 1.5 s', async () => {
    render(<ZoomPercent />)
    expect(region().childElementCount).toBe(0)
    zoomTo(110)
    await show()
    expect(region().textContent).toBe('110%Reset')
    expect(screen.getAllByRole('button').map(b => b.getAttribute('aria-label') ?? b.textContent)).toEqual(['Zoom out', 'Zoom in', 'Reset'])
    goesAfter(1500)
  })

  it('has its words in Korean too', async () => {
    act(() => setLanguage('ko'))
    try {
      render(<ZoomPercent />)
      await show()
      expect(region().textContent).toBe('100%초기화') // hangul-ok: the Korean UI table
    } finally {
      act(() => setLanguage('en'))
    }
  })

  it('reads every step as its own percentage, and its buttons are off exactly at the ends and at the default', async () => {
    render(<ZoomPercent />)
    for (const preset of [100, 67, 500]) {
      defaultTo(String(preset))
      for (const step of ZOOM_STEPS) {
        zoomTo(step)
        await show()
        expect(label()).toBe(`${step}%`)
        expect([off('Zoom out'), off('Zoom in'), off('Reset')], `${step}%, default ${preset}%`).toEqual([step === 25, step === 500, step === preset])
      }
    }
  })

  it('follows a default zoom that changes while it shows', async () => {
    render(<ZoomPercent />)
    zoomTo(125)
    await show()
    expect(off('Reset')).toBe(false)
    defaultTo('125')
    expect(off('Reset')).toBe(true)
  })

  it("a person's further change starts the time again", async () => {
    render(<ZoomPercent />)
    await show()
    wait(1000)
    await show()
    goesAfter(1500)
  })

  // ADR-0596 decision 4: an agent or the setting; no person's change comes with it.
  it('a change by another while it shows puts the new number in and starts the time again', async () => {
    render(<ZoomPercent />)
    zoomTo(110)
    await show()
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
    await show()
    wait(1000)
    await act(async () => void fireEvent.click(button(name)))
    expect(invoke.mock.calls).toEqual([['zoom_window', { step }]])
    goesAfter(5000)
  })

  it('a button that is off does nothing', async () => {
    render(<ZoomPercent />)
    await show()
    await act(async () => void fireEvent.click(button('Reset')))
    expect(invoke).not.toHaveBeenCalled()
  })

  it('the pointer on it holds it, and leaving starts the time in full', async () => {
    render(<ZoomPercent />)
    await show()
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

  it('takes no focus: not as it comes, not by Tab, not by a press', async () => {
    const { terminal } = withFields()
    terminal.focus()
    await show()
    expect(document.activeElement).toBe(terminal)
    expect(screen.getAllByRole('button').map(b => b.tabIndex)).toEqual([-1, -1, -1])
    // A browser moves the focus as the default of the mouse press.
    expect(fireEvent.mouseDown(button('Zoom in'))).toBe(false)
    expect(fireEvent.mouseDown(place())).toBe(false)
  })

  it('a press beside it closes it and reaches what it was meant for; one on it does not close it', async () => {
    const { page } = withFields()
    const pressed = vi.fn()
    page.addEventListener('pointerdown', pressed)
    await show()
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
  ] as const)('%s closes it and gets there', async (_name, on, key) => {
    const target = withFields()[on]
    const typed = vi.fn()
    target.addEventListener('keydown', typed)
    await show()
    expect(fireEvent.keyDown(target, key)).toBe(true)
    expect(typed).toHaveBeenCalledTimes(1)
    expect(region().childElementCount).toBe(0)
  })

  it.each([
    ['Ctrl on its way to a zoom key', 'terminal', { key: 'Control', code: 'ControlLeft', ctrlKey: true }],
    ['a zoom key', 'terminal', { key: '=', code: 'Equal', ctrlKey: true }],
    ['a key that types nothing', 'page', { key: 'ArrowDown', code: 'ArrowDown' }],
  ] as const)('%s leaves it', async (_name, on, key) => {
    const target = withFields()[on]
    await show()
    fireEvent.keyDown(target, key)
    expect(region().childElementCount).toBe(1)
  })
})

describe('its place', () => {
  /** The box as it is drawn on the page as that is laid out: its place and its width, in window px. */
  const standsAt = () => {
    const { results } = vi.mocked(zoomBoxPlace).mock
    const place = results[results.length - 1].value as Record<string, string>
    const inWindowPx = (value: string) => value.replace(/([\d.]+)px/g, (_, n: string) => `${Math.round(Number(n) * pageZoom) / 100}px`)
    const { width, zoom } = (region().firstElementChild!.firstElementChild as HTMLElement).style
    return { top: inWindowPx(place.top), left: inWindowPx(place.left), width: Math.round(parseFloat(width) * Number(zoom) * pageZoom) / 100 }
  }
  const at = (left: number, top: number) => ({ top: `clamp(0px, ${top}px, 100vh - 42px)`, left: `clamp(0px, ${left}px, 100vw - 176px)`, width: 176 })
  const hide = () => act(() => useZoomPercentStore.getState().hide())
  /** The shell moves the window there; the page gets no event for it. */
  const moveWindow = (x: number, y: number) => {
    vi.stubGlobal('screenX', x)
    vi.stubGlobal('screenY', y)
  }

  beforeEach(() => {
    document.documentElement.style.setProperty(TITLE_ROW_HEIGHT_VAR, '40px')
    moveWindow(1000, 300)
  })

  it('is 20 px from the title row and the right edge when it comes up, at every step, in one size, and whole in a smaller window', async () => {
    render(<ZoomPercent />)
    for (const step of ZOOM_STEPS) {
      zoomTo(step)
      await show()
      expect(standsAt(), `${step}%`).toEqual(at(804, 20 + (40 * step) / 100))
      hide()
    }
  })

  it('no notice band moves it: not one that is there when it comes up, nor one that comes, grows or goes', async () => {
    render(
      <>
        <NoticeOverlay>{null}</NoticeOverlay>
        <ZoomPercent />
      </>,
    )
    const bands = vi.spyOn(screen.getByTestId('notice-overlay'), 'getBoundingClientRect')
    const endAt = (bottom: number) => void bands.mockReturnValue({ bottom } as DOMRect)
    endAt(75)
    await show()
    expect(standsAt()).toEqual(at(804, 60))
    for (const bottom of [115, 40]) {
      endAt(bottom)
      fireEvent(window, new Event('resize'))
      zoomTo(percent + 25)
      await someFrames()
      expect(standsAt(), `bands down to ${bottom}`).toEqual(at(804, 60))
    }
  })

  it.each([
    ['a key or the wheel', () => ask()],
    ['its own button', () => act(async () => void fireEvent.click(button('Zoom in')))],
    ['an agent', async () => {}],
  ])('stays where it came up when %s zooms further', async (_name, zoomFurther) => {
    render(<ZoomPercent />)
    await show()
    for (const step of ZOOM_STEPS) {
      await zoomFurther()
      zoomTo(step)
      fireEvent(window, new Event('resize'))
      await someFrames()
      expect(standsAt(), `${step}%`).toEqual(at(804, 60))
    }
  })

  it('stays where it came up when the pointer comes and leaves, also with a zoom after each', async () => {
    render(<ZoomPercent />)
    await show()
    // The window has moved meanwhile: a place taken now would be another one.
    moveWindow(900, 200)
    const there = at(904, 160)
    fireEvent.pointerEnter(place())
    await someFrames()
    expect(standsAt()).toEqual(there)
    zoomTo(200)
    await someFrames()
    expect(standsAt()).toEqual(there)
    fireEvent.pointerLeave(place())
    await someFrames()
    expect(standsAt()).toEqual(there)
    zoomTo(400)
    await ask()
    await someFrames()
    expect(standsAt()).toEqual(there)
  })

  // Neither comes at the same time as the other, and each frame between them is painted.
  it.each([
    ['the page is laid out at the new zoom before the shell tells it', true],
    ['the shell tells the new zoom before the page is laid out at it', false],
  ])('no frame shows it at another place or in another size: %s', async (_name, pageFirst) => {
    render(<ZoomPercent />)
    zoomTo(110)
    await show()
    for (const step of [100, 90, 110, 500, 25]) {
      const before = percent
      if (pageFirst) layOut(WINDOW_WIDTH, step)
      else {
        zoomTo(step)
        layOut(WINDOW_WIDTH, before)
      }
      paint()
      expect(standsAt(), `${step}%, one of the two`).toEqual(at(804, 64))
      expect(label()).toBe(`${pageFirst ? before : step}%`)
      zoomTo(step)
      paint()
      expect(standsAt(), `${step}%, both`).toEqual(at(804, 64))
      expect(label()).toBe(`${step}%`)
    }
  })

  // Up to 10 frames were taken for "both have arrived" once: 42 ms on a fast screen.
  it('stands still also when the shell tells the new zoom much later than the page is laid out at it', async () => {
    render(<ZoomPercent />)
    await show()
    layOut(WINDOW_WIDTH, 200)
    tellRatio()
    for (let i = 0; i < 100; i++) {
      paint()
      expect(standsAt(), `frame ${i}`).toEqual(at(804, 60))
    }
    wait(400)
    paint()
    expect(standsAt()).toEqual(at(804, 60))
    zoomTo(200)
    await someFrames()
    expect(standsAt()).toEqual(at(804, 60))
  })

  it('stands still also when the page is laid out anew just as the scale is taken', async () => {
    render(<ZoomPercent />)
    zoomTo(110)
    await show()
    wait(499)
    layOut(WINDOW_WIDTH, 200)
    wait(1)
    paint()
    expect(standsAt()).toEqual(at(804, 64))
  })

  it('stands still when a further zoom of a person comes while the one before is still arriving', async () => {
    render(<ZoomPercent />)
    await show()
    layOut(WINDOW_WIDTH, 200)
    await ask()
    await someFrames()
    expect(standsAt()).toEqual(at(804, 60))
    zoomTo(200)
    await someFrames()
    expect(standsAt()).toEqual(at(804, 60))
  })

  it('has its size again soon after the window came to a screen of another scale', async () => {
    render(<ZoomPercent />)
    zoomTo(150)
    await show()
    layOut(WINDOW_WIDTH, 150, 2)
    tellRatio()
    wait(500)
    await nextFrame()
    expect(standsAt()).toEqual(at(804, 80))
  })

  // An ordinary window at the right edge of the screen moves left as it widens; a settings window at the lower edge moves up as it grows.
  it.each([
    ['sideways', 800, 300, at(1004, 60)],
    ['upwards', 1000, 244, at(804, 116)],
  ])('keeps its place on the screen when a larger zoom moves the window %s', async (_name, x, y, there) => {
    render(<ZoomPercent />)
    await show()
    zoomTo(250)
    moveWindow(x, y)
    await nextFrame()
    expect(standsAt()).toEqual(there)
  })

  describe('while the zoom that brings it up is under way', () => {
    /** The shell's answer to a report of the minimum size. */
    const report = () => {
      let answer = () => {}
      reports.settled = new Promise<void>(resolve => (answer = resolve))
      return () => act(async () => answer())
    }
    /** At 200 % the window is widened to 1100, and moved left to stay on the screen. */
    const widen = () => {
      moveWindow(900, 300)
      layOut(1100)
    }

    it('it waits for the window that the shell widens, and stands by the right edge of that', async () => {
      render(<ZoomPercent />)
      zoomTo(200)
      const widened = report()
      await ask()
      await someFrames()
      expect(region().childElementCount).toBe(0)
      widen()
      await widened()
      await nextFrame()
      await nextFrame()
      expect(standsAt()).toEqual(at(904, 100))
    })

    it('it does so too when the shell answers before the page has the new zoom', async () => {
      render(<ZoomPercent />)
      await ask()
      zoomTo(200)
      const widened = report()
      await someFrames()
      expect(region().childElementCount).toBe(0)
      widen()
      await widened()
      await nextFrame()
      expect(standsAt()).toEqual(at(904, 100))
    })

    it.each([
      ['the page is laid out at the new zoom', () => layOut(WINDOW_WIDTH, 200)],
      ['the shell tells the new zoom', () => (zoomTo(200), layOut(WINDOW_WIDTH, 100))],
    ])('it comes up once both have arrived, at the right place: first %s', async (_name, first) => {
      render(<ZoomPercent />)
      first()
      await show()
      await someFrames()
      expect(region().childElementCount).toBe(0)
      zoomTo(200)
      await nextFrame()
      expect(standsAt()).toEqual(at(804, 100))
      wait(1000)
      await someFrames()
      expect(standsAt()).toEqual(at(804, 100))
    })

    // Notches of the wheel that waited; or an agent's zoom just before a person's.
    it('it stands right also when a zoom before it, which it was not up for or was closed in, is still arriving', async () => {
      render(<ZoomPercent />)
      await show()
      layOut(WINDOW_WIDTH, 200)
      hide()
      await show()
      zoomTo(200)
      layOut(WINDOW_WIDTH, 250)
      await someFrames()
      zoomTo(250)
      await someFrames()
      expect(standsAt()).toEqual(at(804, 120))
      wait(1000)
      await someFrames()
      expect(standsAt()).toEqual(at(804, 120))
    })

    // Until the shell's first word the zoom counts as 100 %, so the scale taken then is wrong.
    it('it waits for the right scale in a window that starts zoomed and is zoomed at once', async () => {
      layOut(WINDOW_WIDTH, 150)
      render(<ZoomPercent />)
      zoomTo(150)
      zoomTo(175)
      await show()
      wait(499)
      await someFrames()
      expect(region().childElementCount).toBe(0)
      wait(1)
      await someFrames()
      expect(standsAt()).toEqual(at(804, 90))
    })

    it('typing closes it, and it does not come up after that', async () => {
      render(<ZoomPercent />)
      const widened = report()
      await ask()
      fireEvent.keyDown(document.body, { key: 'Escape', code: 'Escape' })
      await widened()
      await nextFrame()
      expect(region().childElementCount).toBe(0)
      expect(frames.size).toBe(0)
    })
  })

  it('takes a fresh place when it comes up again', async () => {
    render(<ZoomPercent />)
    await show()
    zoomTo(200)
    moveWindow(700, 100)
    await nextFrame()
    expect(standsAt()).toEqual(at(1104, 260))
    hide()
    await show()
    expect(standsAt()).toEqual(at(804, 100))
  })

  it('reads the place of the window no longer than it shows', async () => {
    render(<ZoomPercent />)
    await show()
    expect(frames.size).toBe(1)
    hide()
    expect(frames.size).toBe(0)
  })
})
