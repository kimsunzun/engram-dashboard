// The one step that gives a terminal the slot's size (ADR-0564): when it runs, what holds it back, and that xterm and the PTY change together.
// Strategy: xterm is a stand-in whose parser the test runs by hand (`parse`), so "asked for" and "the bytes of before are parsed" are two moments. What the slot does to it and to the PTY goes into one log, in order. The real xterm is measured in slotConsoleRedraw.test.tsx.

import { StrictMode } from 'react'
import { act, cleanup, render } from '@testing-library/react'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'

import type { OutputChunk, ReplaySizeFn, ReplayStartFn, ViewPhase } from '../../api/agentClient'
import { FRAME_TAG_TERMINAL_BYTES } from '../../api/wsFrame'

const ro = vi.hoisted(() => ({ cb: null as ((entries: unknown[]) => void) | null, ringOnce: false }))
globalThis.ResizeObserver = class {
  constructor(cb: (entries: unknown[]) => void) {
    ro.cb = cb
  }
  observe() {
    if (!ro.ringOnce) return
    ro.ringOnce = false
    ro.cb!([{ contentRect: { width: box.width, height: box.height } }])
  }
  unobserve() {}
  disconnect() {}
} as unknown as typeof ResizeObserver
const io = vi.hoisted(() => ({ cb: null as ((entries: unknown[]) => void) | null }))
globalThis.IntersectionObserver = class {
  constructor(cb: (entries: unknown[]) => void) {
    io.cb = cb
  }
  observe() {}
  unobserve() {}
  disconnect() {}
  takeRecords() {
    return []
  }
} as unknown as typeof IntersectionObserver

// ── The slot's box: `cols` × `rows` cells. jsdom has no layout, so both hidden signals are planted on the prototype (slotReconnectResize.test.tsx has the reason). ──
const box = vi.hoisted(() => ({ shown: true, width: 800, height: 400, cols: 120, rows: 50 }))
Object.defineProperty(HTMLElement.prototype, 'offsetParent', {
  configurable: true,
  get: () => (box.shown ? document.body : null),
})
HTMLElement.prototype.getBoundingClientRect = () => new DOMRect(0, 0, box.width, box.height)

const log = vi.hoisted(() => [] as string[])
const conn = vi.hoisted(() => ({ state: 'connected', cbs: new Set<(s: string) => void>() }))
const sub = vi.hoisted(() => ({
  onChunk: null as ((c: OutputChunk) => void) | null,
  onState: null as ((s: ViewPhase) => void) | null,
  onReset: null as (() => void) | null,
  onReplayStart: null as ReplayStartFn | null,
  onReplaySize: null as ReplaySizeFn | null,
}))
vi.mock('../../api/clientFactory', () => ({
  agentClient: {
    subscribeOutput: vi.fn(
      async (
        _viewId: string,
        _agentId: string,
        onChunk: (c: OutputChunk) => void,
        onState: (s: ViewPhase) => void,
        onReset: () => void,
        onReplayStart: ReplayStartFn,
        onReplaySize: ReplaySizeFn,
      ) => {
        Object.assign(sub, { onChunk, onState, onReset, onReplayStart, onReplaySize })
        return { unsubscribe: vi.fn() }
      },
    ),
    writeStdin: vi.fn(async () => undefined),
    resizePty: vi.fn(async (agentId: string, cols: number, rows: number) => {
      log.push(`pty ${agentId} ${cols}x${rows}`)
    }),
    replayView: vi.fn(),
    get connectionState() {
      return conn.state
    },
    onConnectionStateChange: (cb: (s: string) => void) => {
      conn.cbs.add(cb)
      cb(conn.state)
      return () => conn.cbs.delete(cb)
    },
  },
  getAgentClient: vi.fn(),
}))

const store = vi.hoisted(() => ({ agents: [] as unknown[], agentsLoaded: true }))
vi.mock('../../store/agentStore', () => ({
  useAgentStore: (selector: (s: typeof store) => unknown) => selector(store),
}))

const parser = vi.hoisted(() => ({ waiting: [] as Array<() => void>, full: false }))
vi.mock('@xterm/xterm', () => ({
  Terminal: class {
    cols = 80
    rows = 24
    options = {
      set windowsPty(value: { backend?: string; buildNumber?: number }) {
        log.push(`option ${value.backend ?? 'none'} ${value.buildNumber ?? ''}`.trim())
      },
    }
    loadAddon = (addon: { activate?: (terminal: unknown) => void }) => addon.activate?.(this)
    open = vi.fn()
    attachCustomKeyEventHandler = vi.fn()
    reset = vi.fn(() => log.push('reset'))
    write = (data: Uint8Array | string, parsed?: () => void) => {
      if (parser.full) throw new Error('write data discarded')
      parser.waiting.push(() => {
        // ESC c (RIS): xterm's parser calls its own reset().
        if (String(data) === '27,99') this.reset()
        else if (typeof data !== 'string') log.push(new TextDecoder().decode(data))
        parsed?.()
      })
    }
    resize = (cols: number, rows: number) => {
      this.cols = cols
      this.rows = rows
      log.push(`xterm ${cols}x${rows}`)
    }
    onData = vi.fn(() => ({ dispose: vi.fn() }))
    dispose = vi.fn()
    refresh = vi.fn()
    buffer = { active: { cursorY: 0 } }
  },
}))
vi.mock('@xterm/addon-fit', () => ({
  FitAddon: class {
    private terminal: { resize(cols: number, rows: number): void } | null = null
    activate(terminal: { resize(cols: number, rows: number): void }) {
      this.terminal = terminal
    }
    fit() {
      this.terminal?.resize(gpu.attached ? box.cols : (gpu.domCols ?? box.cols), box.rows)
    }
  },
}))
/** `domCols` = the columns the same box has with the DOM renderer, whose cells are wider. A `broken` attach fails halfway: only `dispose` brings the DOM renderer back. */
const gpu = vi.hoisted(() => ({ attached: false, broken: false, domCols: null as number | null }))
vi.mock('@xterm/addon-webgl', () => ({
  WebglAddon: class {
    onContextLoss = vi.fn()
    activate() {
      gpu.attached = true
      if (gpu.broken) throw new Error('webgl unavailable')
    }
    dispose() {
      gpu.attached = false
    }
  },
}))
vi.mock('@xterm/xterm/css/xterm.css', () => ({}))

import { agentClient } from '../../api/clientFactory'
import TerminalSlot from './TerminalSlot'

const AGENT = 'agent-1'
const OTHER = 'agent-2'
const running = (id: string) => ({ id, cwd: 'C:/x', status: { type: 'Running' }, cols: 80, rows: 24, epoch: 7 })

/** xterm parses all it was given. */
const parse = () => {
  for (const next of parser.waiting.splice(0)) next()
}
const phase = (state: ViewPhase) => act(() => sub.onState!(state))
const bytes = (seq: number, text: string) =>
  sub.onChunk!({ seq, tag: FRAME_TAG_TERMINAL_BYTES, bytes: new TextEncoder().encode(text) })
const startReplay = (cols: number, rows: number, conpty = true) => act(() => sub.onReplayStart!({ cols, rows, conpty }))
const replaySize = (cols: number, rows: number) => act(() => sub.onReplaySize!(cols, rows))
/** xterm parses the next `count` writes. */
const parseSome = (count: number) => {
  for (const next of parser.waiting.splice(0, count)) next()
}
/** The box takes another size, and the observer rings. */
const resizeBox = (cols: number, rows: number) => {
  Object.assign(box, { cols, rows })
  act(() => ro.cb!([{ contentRect: { width: box.width, height: box.height } }]))
}
const rest = (ms: number) => act(() => void vi.advanceTimersByTime(ms))
const setConnection = (state: 'connected' | 'reconnecting') =>
  act(() => {
    conn.state = state
    if (state !== 'connected') sub.onState?.('detached')
    for (const cb of conn.cbs) cb(state)
  })
const flush = () =>
  act(async () => {
    await Promise.resolve()
    await Promise.resolve()
  })

/** The browser says whether the slot is on the screen. */
const seen = (visible: boolean) =>
  act(() => io.cb!([{ isIntersecting: visible, intersectionRatio: visible ? 1 : 0 }]))

/** `unseen`: the browser has not said yet that the slot is visible. */
async function mount({ unseen = false } = {}) {
  const view = render(<TerminalSlot viewId="v1" agentId={AGENT} />)
  await flush()
  if (!unseen) seen(true)
  parse()
  return {
    ...view,
    show: async (id: string) => {
      view.rerender(<TerminalSlot viewId="v1" agentId={id} />)
      await flush()
    },
  }
}

/** A slot whose terminal lives and already has the box's size. */
async function mountLive() {
  const view = await mount()
  phase('live')
  parse()
  expect(log.slice(-2)).toEqual(['xterm 120x50', 'pty agent-1 120x50'])
  log.length = 0
  return view
}

beforeEach(() => {
  vi.useFakeTimers()
  Object.assign(box, { shown: true, width: 800, height: 400, cols: 120, rows: 50 })
  Object.assign(store, { agents: [running(AGENT), running(OTHER)], agentsLoaded: true })
  conn.state = 'connected'
  conn.cbs.clear()
  Object.assign(parser, { waiting: [], full: false })
  Object.assign(gpu, { attached: false, broken: false, domCols: null })
  ro.ringOnce = false
  log.length = 0
})
afterEach(() => {
  cleanup()
  vi.useRealTimers()
  vi.restoreAllMocks()
  delete document.documentElement.dataset.device
})

describe('an attach draws the replay at the size of its console, then takes the size of the slot', () => {
  it('the bytes of before keep their size, the replay is drawn at the PTY size, the slot size comes last on both sides', async () => {
    await mount()
    log.length = 0
    bytes(0, 'before')
    act(() => sub.onReset!())
    startReplay(80, 36)
    bytes(0, 'replay')
    phase('live')
    // Nothing touches the terminal while it still has bytes of before.
    expect(log).toEqual([])
    parse()
    expect(log).toEqual(['before', 'reset', 'option conpty 21376', 'xterm 80x36', 'replay', 'xterm 120x50', 'pty agent-1 120x50'])
  })

  it('an agent swapped in clears the screen behind the bytes of the old one, and its replay follows', async () => {
    const { show } = await mountLive()
    bytes(0, 'old agent')
    await show(OTHER)
    startReplay(80, 36)
    bytes(0, 'replay')
    phase('live')
    expect(log).toEqual([])
    parse()
    expect(log).toEqual(['old agent', 'reset', 'option conpty 21376', 'xterm 80x36', 'replay', 'xterm 120x50', 'pty agent-2 120x50'])
  })

  it('frames numbered from 0 again are drawn although the screen is not cleared yet', async () => {
    await mount()
    log.length = 0
    bytes(0, 'before')
    act(() => sub.onReset!())
    bytes(0, 'again')
    parse()
    expect(log).toEqual(['before', 'reset', 'again'])
  })

  it('a console that is not a Windows one takes the option away again', async () => {
    await mount()
    log.length = 0
    startReplay(80, 36)
    startReplay(80, 36, false)
    parse()
    expect(log).toEqual(['option conpty 21376', 'xterm 80x36', 'option none', 'xterm 80x36'])
  })

  it('without facts the replay is drawn at the size the terminal has', async () => {
    await mount()
    log.length = 0
    bytes(0, 'replay')
    phase('live')
    parse()
    expect(log).toEqual(['replay', 'xterm 120x50', 'pty agent-1 120x50'])
  })

  it('a step asked for before a replay without facts does not run in front of it', async () => {
    await mountLive()
    resizeBox(100, 40)
    rest(50)
    phase('buffering')
    bytes(0, 'replay')
    phase('live')
    parse()
    expect(log).toEqual(['replay', 'xterm 100x40', 'pty agent-1 100x40'])
  })

  it('a second replay voids the step of the first one', async () => {
    await mount()
    startReplay(80, 36)
    phase('live')
    // Both replays are here before xterm parsed anything: the step of the first would change the PTY under the second.
    phase('buffering')
    startReplay(90, 40)
    bytes(0, 'second')
    phase('live')
    log.length = 0
    parse()
    expect(log).toEqual([
      'option conpty 21376',
      'xterm 80x36',
      'option conpty 21376',
      'xterm 90x40',
      'second',
      'xterm 120x50',
      'pty agent-1 120x50',
    ])
  })

  it('a slot that shows another agent, or none any more, does not take the size of a replay of before', async () => {
    const { show, unmount } = await mount()
    startReplay(80, 36)
    await show(OTHER)
    log.length = 0
    parse()
    expect(log).toEqual(['reset'])
    log.length = 0
    startReplay(80, 36)
    unmount()
    parse()
    expect(log).toEqual([])
  })

  // ADR-0567
  it('a history whose size changed is drawn part by part, then the slot size comes on both sides, once', async () => {
    await mount()
    log.length = 0
    startReplay(80, 24)
    bytes(0, 'first')
    replaySize(100, 24)
    bytes(1, 'wider')
    replaySize(100, 36)
    replaySize(90, 36)
    phase('live')
    expect(log).toEqual([])
    parse()
    expect(log).toEqual([
      'option conpty 21376',
      'xterm 80x24',
      'first',
      'xterm 100x24',
      'wider',
      'xterm 100x36',
      'xterm 90x36',
      'xterm 120x50',
      'pty agent-1 120x50',
    ])
  })

  it('a slot that shows another agent, or none any more, does not take the sizes inside a replay of before', async () => {
    const { show, unmount } = await mount()
    startReplay(80, 24)
    replaySize(80, 36)
    const late = sub.onReplaySize!
    await show(OTHER)
    log.length = 0
    parse()
    late(70, 30)
    parse()
    expect(log).toEqual(['reset'])
    log.length = 0
    startReplay(80, 24)
    replaySize(80, 36)
    unmount()
    parse()
    expect(log).toEqual([])
  })

  it('a replay that failed for good still sends the size', async () => {
    await mount()
    log.length = 0
    phase('buffering')
    phase('error')
    parse()
    expect(log).toEqual(['xterm 120x50', 'pty agent-1 120x50'])
  })
})

describe('the size is measured with the renderer the slot keeps', () => {
  it.each([
    ['the attached WebGL renderer', false, 173],
    ['the DOM renderer after a failed WebGL attach', true, 163],
  ])('a replay drawn before the slot is seen: one size, that of %s', async (_what, broken, cols) => {
    vi.spyOn(console, 'warn').mockImplementation(() => {})
    Object.assign(box, { cols: 173 })
    Object.assign(gpu, { broken, domCols: 163 })
    await mount({ unseen: true })
    startReplay(173, 50)
    phase('live')
    log.length = 0
    parse()
    expect(log).toEqual(['option conpty 21376', 'xterm 173x50'])
    log.length = 0
    seen(true)
    parse()
    expect(log).toEqual([`xterm ${cols}x50`, `pty agent-1 ${cols}x50`])
  })

  it('seen before the replay is parsed: the size goes out once', async () => {
    await mount({ unseen: true })
    log.length = 0
    phase('live')
    seen(true)
    parse()
    expect(log).toEqual(['xterm 120x50', 'pty agent-1 120x50'])
  })

  it('a slot that is never seen changes neither side', async () => {
    await mount({ unseen: true })
    log.length = 0
    seen(false)
    phase('live')
    parse()
    resizeBox(100, 40)
    rest(50)
    parse()
    expect(log).toEqual([])
  })

  it('a slot shown again waits for its renderer too', async () => {
    gpu.domCols = 110
    await mountLive()
    seen(false)
    // Its box is back, the browser has not said so yet.
    phase('buffering')
    phase('live')
    parse()
    expect(log).toEqual([])
    seen(true)
    parse()
    expect(log).toEqual(['xterm 120x50', 'pty agent-1 120x50'])
  })
})

describe('a new size of the box reaches both sides in one step, 50 ms after it rests', () => {
  it('neither side changes before, and each once after', async () => {
    await mountLive()
    resizeBox(100, 40)
    rest(49)
    resizeBox(90, 30)
    rest(49)
    parse()
    expect(log).toEqual([])
    rest(1)
    // The bytes xterm already has were made for the old size.
    expect(log).toEqual([])
    parse()
    expect(log).toEqual(['xterm 90x30', 'pty agent-1 90x30'])
    rest(1000)
    parse()
    expect(log).toHaveLength(2)
  })

  it('down and up within the rest never reaches xterm', async () => {
    await mountLive()
    resizeBox(120, 20)
    rest(30)
    resizeBox(120, 50)
    rest(50)
    parse()
    expect(log).toEqual(['xterm 120x50', 'pty agent-1 120x50'])
  })

  it('a replay that ends while the size has not rested leaves the step to the timer', async () => {
    await mount()
    log.length = 0
    resizeBox(100, 40)
    phase('live')
    parse()
    expect(log).toEqual([])
    resizeBox(90, 30)
    rest(50)
    parse()
    expect(log).toEqual(['xterm 90x30', 'pty agent-1 90x30'])
  })

  it('a step still waiting for the bytes of before does not run once the box moves again', async () => {
    await mountLive()
    resizeBox(100, 40)
    rest(50)
    resizeBox(95, 35)
    parse()
    expect(log).toEqual([])
    resizeBox(90, 30)
    rest(50)
    parse()
    expect(log).toEqual(['xterm 90x30', 'pty agent-1 90x30'])
  })

  // The first of the two mounts leaves no timer behind that the slot would wait for.
  it('under a StrictMode double mount whose first half saw a size change, the replay still ends in the step', async () => {
    ro.ringOnce = true
    render(
      <StrictMode>
        <TerminalSlot viewId="v1" agentId={AGENT} />
      </StrictMode>,
    )
    await flush()
    seen(true)
    parse()
    log.length = 0
    phase('live')
    parse()
    expect(log).toEqual(['xterm 120x50', 'pty agent-1 120x50'])
  })

  it('an agent swapped in within the rest gets the size after its own replay, the old one none', async () => {
    const { show } = await mountLive()
    resizeBox(100, 40)
    rest(20)
    await show(OTHER)
    log.length = 0
    rest(50)
    parse()
    expect(log).toEqual(['reset'])
    log.length = 0
    phase('live')
    parse()
    expect(log).toEqual(['xterm 100x40', 'pty agent-2 100x40'])
  })

  // Each happens between the step being asked for and the bytes of before being parsed.
  it.each<[string, (view: Awaited<ReturnType<typeof mountLive>>) => void]>([
    ['hidden', () => Object.assign(box, { shown: false })],
    ['without width', () => Object.assign(box, { width: 0 })],
    ['without height', () => Object.assign(box, { height: 0 })],
    ['disconnected', () => setConnection('reconnecting')],
    ['waiting for a replay', () => phase('buffering')],
    ['detached though its agent lives', () => phase('detached')],
    ['unmounted', view => view.unmount()],
  ])('a slot that is %s by then changes neither side', async (_what, happens) => {
    const view = await mountLive()
    resizeBox(100, 40)
    rest(50)
    happens(view)
    parse()
    expect(log).toEqual([])
  })

  it('a slot mounted while disconnected changes neither side until its replay is drawn', async () => {
    conn.state = 'reconnecting'
    await mount()
    log.length = 0
    resizeBox(100, 40)
    rest(50)
    parse()
    setConnection('connected')
    parse()
    expect(log).toEqual([])
    phase('buffering')
    phase('live')
    parse()
    expect(log).toEqual(['xterm 100x40', 'pty agent-1 100x40'])
  })

  it('shown again, the slot takes the size it has now', async () => {
    await mountLive()
    seen(false)
    Object.assign(box, { cols: 100, rows: 40 })
    seen(true)
    expect(log).toEqual([])
    parse()
    expect(log).toEqual(['xterm 100x40', 'pty agent-1 100x40'])
  })

  it('a phone neither fits nor sends', async () => {
    document.documentElement.dataset.device = 'phone'
    await mount()
    log.length = 0
    phase('live')
    resizeBox(100, 40)
    rest(50)
    parse()
    expect(log).toEqual(['xterm 80x24'])
  })
})

// ADR-0555 · ADR-0567
describe('a phone draws a replay at the sizes it was written at', () => {
  const listed = (cols: number, rows: number) => (store.agents = [{ ...running(AGENT), cols, rows }])
  const replays = () => vi.mocked(agentClient.replayView).mock.calls.length
  beforeEach(() => {
    document.documentElement.dataset.device = 'phone'
    vi.mocked(agentClient.replayView).mockClear()
  })

  it('and takes its listed size again behind it, before the cursor is brought into view', async () => {
    listed(100, 40)
    const heights = vi.spyOn(HTMLElement.prototype, 'offsetHeight', 'get').mockImplementation(() => {
      log.push('cursor')
      return 0
    })
    await mount()
    log.length = 0
    startReplay(80, 24)
    bytes(0, 'first')
    replaySize(90, 36)
    bytes(1, 'second')
    phase('live')
    parse()
    expect(log).toEqual(['option conpty 21376', 'xterm 80x24', 'first', 'xterm 90x36', 'second', 'xterm 100x40', 'cursor'])
    heights.mockRestore()
  })

  it('and keeps the last of them while the listed size is not known; when it comes, the replay is asked for again', async () => {
    store.agents = []
    store.agentsLoaded = false
    const { show } = await mount()
    log.length = 0
    startReplay(100, 24)
    replaySize(100, 40)
    phase('live')
    parse()
    expect(log).toEqual(['option conpty 21376', 'xterm 100x24', 'xterm 100x40'])
    expect(replays()).toBe(0)

    // It equals the size the terminal has: what is drawn was still drawn without knowing it.
    listed(100, 40)
    await show(AGENT)
    expect(replays()).toBe(1)
  })

  it.each([
    ['another one than the terminal has', 120, 50],
    ['the one the terminal has at that moment', 90, 36],
  ])('a new listed size that arrives while a replay is parsed, %s: taken behind the replay, and the replay is asked for again', async (_what, cols, rows) => {
    listed(80, 24)
    const { show } = await mount()
    log.length = 0
    startReplay(90, 36)
    bytes(0, 'first')
    replaySize(80, 24)
    bytes(1, 'second')
    phase('live')
    parseSome(1)
    expect(log).toEqual(['option conpty 21376', 'xterm 90x36'])
    log.length = 0

    listed(cols, rows)
    await show(AGENT)
    expect(log).toEqual([])
    expect(replays()).toBe(1)
    parse()
    expect(log.slice(0, 3)).toEqual(['first', 'xterm 80x24', 'second'])
    expect(new Set(log.slice(3))).toEqual(new Set([`xterm ${cols}x${rows}`]))

    await show(AGENT)
    expect(replays()).toBe(1)
  })

  it('an agent swapped in while a replay is parsed: the terminal does not stay at a size of the past', async () => {
    store.agents = [running(AGENT), running(OTHER)]
    const { show } = await mount()
    startReplay(90, 36)
    phase('live')
    parseSome(1)
    log.length = 0
    await show(OTHER)
    parse()
    expect(log).toEqual(['xterm 80x24', 'reset'])
    expect(replays()).toBe(0)
  })
})

describe('a reconnect', () => {
  it('sends the size changed meanwhile after its replay, and nothing before', async () => {
    await mountLive()
    setConnection('reconnecting')
    resizeBox(100, 40)
    rest(50)
    parse()
    setConnection('connected')
    parse()
    phase('buffering')
    parse()
    expect(log).toEqual([])
    startReplay(120, 50)
    phase('live')
    parse()
    expect(log).toEqual(['option conpty 21376', 'xterm 120x50', 'xterm 100x40', 'pty agent-1 100x40'])
  })
})

describe('xterm refuses every write while 50 MB wait to be parsed', () => {
  it('a replay is still handed over to its end, each refusal is logged, and the slot goes on after it', async () => {
    const said = vi.spyOn(console, 'error').mockImplementation(() => {})
    await mountLive()
    parser.full = true
    // A throw in any of these stops the flush in `ProtocolClient`, and the view never goes live.
    phase('buffering')
    act(() => sub.onReset!())
    startReplay(80, 36)
    bytes(0, 'lost')
    phase('live')
    // The reset, the size, the bytes, the size step and what a paste waits for.
    expect(said).toHaveBeenCalledTimes(5)

    parser.full = false
    bytes(1, 'next')
    resizeBox(100, 40)
    rest(50)
    parse()
    expect(log).toEqual(['next', 'xterm 100x40', 'pty agent-1 100x40'])
  })
})

describe('an agent that is gone: the terminal is fitted alone', () => {
  const ended = () => (store.agents = [{ ...running(AGENT), status: { type: 'Exited', code: 0 } }])
  const reaped = () => (store.agents = [])

  it.each([
    ['ended', ended, 'live'],
    ['no longer in the list', reaped, 'detached'],
  ] as const)('%s: the box still sizes it, and nothing is sent', async (_what, goes, then) => {
    const { show } = await mountLive()
    // The list first, as the client hands it out.
    goes()
    await show(AGENT)
    phase(then)
    parse()
    log.length = 0
    resizeBox(100, 40)
    rest(50)
    parse()
    expect(log).toEqual(['xterm 100x40'])
  })

  it.each([
    ['ended', ended],
    ['no longer in the list', reaped],
  ])('%s before the link dropped: fitted once it is back, though no replay comes', async (_what, goes) => {
    const { show } = await mountLive()
    goes()
    await show(AGENT)
    setConnection('reconnecting')
    parse()
    log.length = 0
    resizeBox(100, 40)
    rest(50)
    parse()
    expect(log).toEqual([])
    setConnection('connected')
    parse()
    expect(log).toEqual(['xterm 100x40'])
  })

  it('a slot that opens on a gone agent is fitted when its first phase says that nothing comes', async () => {
    reaped()
    await mount()
    log.length = 0
    parse()
    expect(log).toEqual([])
    phase('detached')
    parse()
    expect(log).toEqual(['xterm 120x50'])
  })
})
