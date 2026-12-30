// Ctrl+wheel (ADR-0595): one step a notch, who does not get the turn, who keeps it, and one call at a time. The events are made with the numbers Blink
//   gives them; whether WebView2 gives the same with a real wheel or touchpad can only be tried there.

import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'

const invoke = vi.hoisted(() => vi.fn(async (_cmd: string, _args?: unknown): Promise<unknown> => undefined))
vi.mock('@tauri-apps/api/core', () => ({ invoke, Channel: class {} }))
vi.mock('@tauri-apps/api/event', () => ({ listen: vi.fn(async () => vi.fn()) }))
const dialog = vi.hoisted(() => ({ open: false }))
vi.mock('../components/ui/modalStack', async importOriginal => ({
  ...(await importOriginal<typeof import('../components/ui/modalStack')>()),
  modalOpen: () => dialog.open,
}))

import { windowFrame, type WindowFrame } from '../components/layout/dock/windowFrame'
import { __resetKeyFailuresForTest, keyFailures } from '../keymap/keyFailures'
import { useZoomPercentStore } from '../store/zoomPercentStore'
import './zoomCommands'
import { ZOOM_STEPS } from './zoomSteps'
import { installZoomWheel } from './zoomWheel'

let percent = 100
let dispose = () => {}

/** `notches` up = positive, on a PC that scrolls `linePx` a notch. Blink divides both deltas by the zoom; `wheelDeltaY` is an integer. */
function turn(target: Element, notches: number, { linePx = 100, ctrlKey = true, page = false } = {}): WheelEvent {
  const zoom = percent / 100
  const e = new WheelEvent('wheel', {
    bubbles: true,
    cancelable: true,
    ctrlKey,
    deltaMode: page ? WheelEvent.DOM_DELTA_PAGE : WheelEvent.DOM_DELTA_PIXEL,
    deltaY: page ? -notches : (-notches * linePx) / zoom,
  })
  Object.defineProperty(e, 'wheelDeltaY', { value: Math.trunc((notches * 120) / zoom) })
  target.dispatchEvent(e)
  return e
}

const answer = (changed = true) => ({ percent: 110, default_percent: 100, changed })
const steps = () => invoke.mock.calls.map(([cmd, args]) => (cmd === 'zoom_window' ? (args as { step: string }).step : cmd))
const settle = async () => {
  for (let i = 0; i < 50; i++) await Promise.resolve()
}

beforeEach(() => {
  percent = 100
  dialog.open = false
  invoke.mockReset().mockImplementation(async () => answer())
  vi.spyOn(windowFrame, 'current').mockImplementation(() => ({ zoom: percent / 100 }) as WindowFrame)
  __resetKeyFailuresForTest()
  useZoomPercentStore.setState({ shown: null })
  document.body.innerHTML = '<div id="page"></div><div class="xterm"><div id="terminal"></div></div><div data-reference-graph><canvas id="graph"></canvas></div>'
  dispose = installZoomWheel()
})
afterEach(() => {
  dispose()
  vi.restoreAllMocks()
  document.body.innerHTML = ''
})

const at = (id: string) => document.getElementById(id)!

describe('one step a notch', () => {
  it.each(ZOOM_STEPS)('at zoom %i, up = larger, down = smaller, and the box shows', async step => {
    percent = step
    turn(at('page'), 1)
    await settle()
    expect(steps()).toEqual(['in'])
    expect(useZoomPercentStore.getState().shown).not.toBeNull()
    turn(at('page'), -1)
    await settle()
    expect(steps()).toEqual(['in', 'out'])
  })

  it.each([
    ['one line', { linePx: 34 }],
    ['ten lines', { linePx: 333 }],
    ['a page', { page: true }],
  ])('whatever a notch scrolls: %s', async (_name, how) => {
    turn(at('page'), 1, how)
    await settle()
    expect(steps()).toEqual(['in'])
  })

  // The zoom before the last step, up to half as large or twice as large, is still what the page knows.
  it('counts one notch also when the page has not heard of the last step yet', async () => {
    percent = 33
    const e = new WheelEvent('wheel', { bubbles: true, cancelable: true, ctrlKey: true, deltaY: -100 / 0.5 })
    Object.defineProperty(e, 'wheelDeltaY', { value: 240 })
    at('page').dispatchEvent(e)
    await settle()
    expect(steps()).toEqual(['in'])
  })

  it('small turns of a touchpad add up to steps', async () => {
    for (let i = 0; i < 20; i++) turn(at('page'), 0.1)
    await settle()
    expect(steps()).toEqual(['in', 'in'])
  })

  // Every small event of a pinch says a whole notch.
  it('a pinch goes by what it scrolls', async () => {
    for (let i = 0; i < 20; i++) turn(at('page'), 1, { linePx: 3.3 })
    await settle()
    expect(steps()).toEqual(['in', 'in'])
  })
})

describe('whose turn it is', () => {
  it('a terminal under the pointer does not get it, and nothing scrolls', async () => {
    const terminal = vi.fn()
    at('terminal').addEventListener('wheel', terminal)
    expect(turn(at('terminal'), 1).defaultPrevented).toBe(true)
    await settle()
    expect(terminal).not.toHaveBeenCalled()
    expect(steps()).toEqual(['in'])
  })

  it.each([
    ['without Ctrl', 'terminal', false, false],
    ['over the reference graph', 'graph', true, false],
    ['under a dialog', 'page', true, true],
  ])('%s it goes on untouched and zooms nothing', async (_name, id, ctrlKey, open) => {
    dialog.open = open
    const reached = vi.fn()
    at(id).addEventListener('wheel', reached)
    expect(turn(at(id), 1, { ctrlKey }).defaultPrevented).toBe(false)
    await settle()
    expect(reached).toHaveBeenCalledTimes(1)
    expect(invoke).not.toHaveBeenCalled()
  })

  it('after it is taken down nothing listens', async () => {
    dispose()
    expect(turn(at('page'), 1).defaultPrevented).toBe(false)
    await settle()
    expect(invoke).not.toHaveBeenCalled()
  })
})

describe('one call at a time', () => {
  const answers: ((value: unknown) => void)[] = []
  beforeEach(() => {
    answers.length = 0
    invoke.mockImplementation(() => new Promise(resolve => answers.push(resolve)))
  })

  it('a fast turn asks for the next step when the last one is answered', async () => {
    for (let i = 0; i < 3; i++) turn(at('page'), 1)
    for (const asked of [1, 2, 3]) {
      await settle()
      expect(steps()).toHaveLength(asked)
      answers[asked - 1](answer())
    }
    await settle()
    expect(steps()).toEqual(['in', 'in', 'in'])
  })

  it('turns back and forth meanwhile cancel out', async () => {
    for (const notch of [1, 1, 1, -1, -1]) turn(at('page'), notch)
    answers[0](answer())
    await settle()
    expect(steps()).toEqual(['in'])
  })

  it('the rest of a turn is dropped at the limit', async () => {
    for (let i = 0; i < 3; i++) turn(at('page'), 1)
    answers[0](answer(false))
    await settle()
    expect(steps()).toEqual(['in'])
  })

  it('a refusal is shown like that of a click, and the wheel goes on working', async () => {
    vi.spyOn(console, 'warn').mockImplementation(() => {})
    invoke.mockRejectedValueOnce('no such window')
    turn(at('page'), 1)
    await settle()
    expect(keyFailures()).toHaveLength(1)
    turn(at('page'), -1)
    await settle()
    expect(steps()).toEqual(['in', 'out'])
  })
})
