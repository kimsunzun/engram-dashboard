// The one step that gives a terminal the slot's size (ADR-0564): when it runs, what holds it back, and that xterm and the PTY change together.
// Strategy: xterm is a stand-in whose parser the test runs by hand (`parse`), so "asked for" and "the bytes of before are parsed" are two moments. What the slot does to it and to the PTY goes into one log, in order. The real xterm is measured in slotConsoleRedraw.test.tsx.

import { act, cleanup, render } from '@testing-library/react'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'

import type { OutputChunk, ReplayStartFn, ViewPhase } from '../../api/agentClient'
import { FRAME_TAG_TERMINAL_BYTES } from '../../api/wsFrame'

const ro = vi.hoisted(() => ({ cb: null as ((entries: unknown[]) => void) | null }))
globalThis.ResizeObserver = class {
  constructor(cb: (entries: unknown[]) => void) {
    ro.cb = cb
  }
  observe() {}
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
      ) => {
        Object.assign(sub, { onChunk, onState, onReset, onReplayStart })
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

const parser = vi.hoisted(() => ({ waiting: [] as Array<() => void>, windowsPty: undefined as unknown }))
vi.mock('@xterm/xterm', () => ({
  Terminal: class {
    cols = 80
    rows = 24
    options = {
      set windowsPty(value: unknown) {
        parser.windowsPty = value
      },
    }
    loadAddon = (addon: { activate?: (terminal: unknown) => void }) => addon.activate?.(this)
    open = vi.fn()
    attachCustomKeyEventHandler = vi.fn()
    reset = vi.fn(() => log.push('reset'))
    write = (data: Uint8Array | string, parsed?: () => void) => {
      parser.waiting.push(() => {
        if (typeof data !== 'string') log.push(new TextDecoder().decode(data))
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
      this.terminal?.resize(box.cols, box.rows)
    }
  },
}))
vi.mock('@xterm/addon-webgl', () => ({
  WebglAddon: class {
    onContextLoss = vi.fn()
    dispose = vi.fn()
  },
}))
vi.mock('@xterm/xterm/css/xterm.css', () => ({}))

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

async function mount(agentId = AGENT) {
  const view = render(<TerminalSlot viewId="v1" agentId={agentId} />)
  await flush()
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
  parser.waiting = []
  parser.windowsPty = undefined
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
    expect(parser.windowsPty).toEqual({ backend: 'conpty', buildNumber: 21376 })
    parse()
    expect(log).toEqual(['reset', 'before', 'xterm 80x36', 'replay', 'xterm 120x50', 'pty agent-1 120x50'])
  })

  it('a console that is not a Windows one takes the option away again', async () => {
    await mount()
    startReplay(80, 36)
    startReplay(80, 36, false)
    expect(parser.windowsPty).toEqual({})
  })

  it('without facts the replay is drawn at the size the terminal has', async () => {
    await mount()
    log.length = 0
    bytes(0, 'replay')
    phase('live')
    parse()
    expect(log).toEqual(['replay', 'xterm 120x50', 'pty agent-1 120x50'])
    expect(parser.windowsPty).toBeUndefined()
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
    expect(log).toEqual(['xterm 80x36', 'xterm 90x40', 'second', 'xterm 120x50', 'pty agent-1 120x50'])
  })

  it('a slot that shows another agent, or none any more, does not take the size of a replay of before', async () => {
    const { show, unmount } = await mount()
    startReplay(80, 36)
    await show(OTHER)
    log.length = 0
    parse()
    expect(log).toEqual([])
    startReplay(80, 36)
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

  it('an agent swapped in within the rest gets the size after its own replay, the old one none', async () => {
    const { show } = await mountLive()
    resizeBox(100, 40)
    rest(20)
    await show(OTHER)
    log.length = 0
    rest(50)
    parse()
    expect(log).toEqual([])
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
    act(() => io.cb!([{ isIntersecting: false, intersectionRatio: 0 }]))
    Object.assign(box, { cols: 100, rows: 40 })
    act(() => io.cb!([{ isIntersecting: true, intersectionRatio: 1 }]))
    expect(log).toEqual([])
    parse()
    expect(log).toEqual(['xterm 100x40', 'pty agent-1 100x40'])
  })

  it('a phone neither fits, nor sends, nor takes the size of a replay', async () => {
    document.documentElement.dataset.device = 'phone'
    await mount()
    log.length = 0
    startReplay(90, 36)
    phase('live')
    resizeBox(100, 40)
    rest(50)
    parse()
    expect(log).toEqual([])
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
    expect(log).toEqual(['xterm 120x50', 'xterm 100x40', 'pty agent-1 100x40'])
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
