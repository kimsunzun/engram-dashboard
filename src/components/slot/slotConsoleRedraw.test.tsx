// What a size change does to the lines of a real xterm (ADR-0564), against a console that redraws its whole screen as the Windows one does.
// xterm is not opened (jsdom draws nothing), so `fit()` is replaced by "resize to the slot"; its parser, its buffer and its write callbacks are the real ones.
// Not covered: what the stand-in leaves out of a real console — reflow of wrapped lines, output while it resizes (docs/process/S91-screen-bugs/trd-resize.md §1 has the numbers of the real one).

import type { Terminal as XTerm } from '@xterm/xterm'
import { act, cleanup, render } from '@testing-library/react'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'

import type { OutputChunk, ReplaySizeFn, ReplayStartFn, ViewPhase } from '../../api/agentClient'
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
Object.defineProperty(HTMLElement.prototype, 'offsetParent', { configurable: true, get: () => document.body })
HTMLElement.prototype.getBoundingClientRect = () => new DOMRect(0, 0, 800, 400)

const COLS = 80
const PROMPT = 'PS>'

/**
 * A Windows console after printed lines and a prompt: its screen keeps only the last `rows` lines. A size change pulls none of the older ones back, and then the whole screen is written
 * again from the top row.
 */
class ConsoleStandIn {
  private screen: string[]
  constructor(
    printed: string[],
    private rows: number,
  ) {
    this.screen = [...printed, PROMPT].slice(-rows)
  }
  redraw(): string {
    const lines = Array.from({ length: this.rows }, (_, i) => `${this.screen[i] ?? ''}\x1b[K`)
    return `\x1b[H${lines.join('\r\n')}\x1b[${this.screen.length};${PROMPT.length + 1}H`
  }
  /** What it writes on a new size — nothing when it already has it. */
  resize(rows: number): string {
    if (rows === this.rows) return ''
    this.rows = rows
    this.screen = this.screen.slice(-rows)
    return this.redraw()
  }
}

const state = vi.hoisted(() => ({
  terminal: null as unknown,
  slotRows: 36,
  fit: null as (() => void) | null,
  seq: 0,
  console: null as { resize(rows: number): string } | null,
  onChunk: null as ((c: OutputChunk) => void) | null,
  onState: null as ((s: ViewPhase) => void) | null,
  onReset: null as (() => void) | null,
  onReplayStart: null as ReplayStartFn | null,
  onReplaySize: null as ReplaySizeFn | null,
}))

const writeBytes = (bytes: Uint8Array) => state.onChunk!({ seq: state.seq++, tag: FRAME_TAG_TERMINAL_BYTES, bytes })
const write = (text: string) => writeBytes(new TextEncoder().encode(text))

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
        Object.assign(state, { onChunk, onState, onReset, onReplayStart, onReplaySize })
        return { unsubscribe: vi.fn() }
      },
    ),
    writeStdin: vi.fn(async () => undefined),
    resizePty: vi.fn(async (_agentId: string, _cols: number, rows: number) => {
      const redraw = state.console!.resize(rows)
      if (redraw) write(redraw)
    }),
    connectionState: 'connected',
    onConnectionStateChange: (cb: (s: string) => void) => {
      cb('connected')
      return () => {}
    },
  },
  getAgentClient: vi.fn(),
}))
const store = vi.hoisted(() => ({
  agents: [{ id: 'agent-1', cwd: 'C:/x', status: { type: 'Running' }, cols: 80, rows: 36, epoch: 7 }],
  agentsLoaded: true,
}))
vi.mock('../../store/agentStore', () => ({
  useAgentStore: (selector: (s: typeof store) => unknown) => selector(store),
}))

vi.mock('@xterm/xterm', async importActual => {
  const actual = await importActual<typeof import('@xterm/xterm')>()
  return {
    Terminal: class extends actual.Terminal {
      constructor(options?: ConstructorParameters<typeof actual.Terminal>[0]) {
        super(options)
        state.terminal = this
      }
      open(): void {}
    },
  }
})
vi.mock('@xterm/addon-fit', () => ({
  FitAddon: class {
    private terminal: XTerm | null = null
    activate(terminal: XTerm) {
      this.terminal = terminal
    }
    dispose() {}
    fit() {
      if (state.fit) state.fit()
      else this.terminal?.resize(COLS, state.slotRows)
    }
  },
}))
vi.mock('@xterm/addon-webgl', () => ({
  WebglAddon: class {
    activate() {}
    dispose() {}
    onContextLoss() {}
  },
}))
vi.mock('@xterm/xterm/css/xterm.css', () => ({}))

import TerminalSlot from './TerminalSlot'

const printed = Array.from({ length: 120 }, (_, i) => `line ${i + 1}`)
const drawn = (): string[] => {
  const { active } = (state.terminal as XTerm).buffer
  return Array.from({ length: active.length }, (_, i) => active.getLine(i)!.translateToString(true)).filter(l => l !== '')
}
/** Every timer runs out: the rest of the box, xterm's parser, and what the console answers. */
const settle = () => act(async () => void (await vi.runAllTimersAsync()))

/** A slot of `slotRows` attaches to a console of 36 rows that holds the printed lines. */
async function attach(slotRows: number, history: (console: ConsoleStandIn) => string): Promise<void> {
  const console = new ConsoleStandIn(printed, 36)
  Object.assign(state, { console, slotRows })
  render(<TerminalSlot viewId="v1" agentId="agent-1" />)
  act(() => io.cb!([{ isIntersecting: true, intersectionRatio: 1 }]))
  await settle()
  act(() => {
    state.onReplayStart!({ cols: COLS, rows: 36, conpty: true })
    write(history(console))
    state.onState!('live')
  })
  await settle()
}
const lines = `${printed.join('\r\n')}\r\n${PROMPT}`

beforeEach(() => {
  vi.useFakeTimers()
  Object.assign(state, { slotRows: 36, fit: null, seq: 0 })
})
afterEach(() => {
  cleanup()
  vi.useRealTimers()
  vi.restoreAllMocks()
})

describe('the lines of a terminal stay when its size changes', () => {
  it('rows grow from 36 to 50: every printed line is there once', async () => {
    await attach(36, () => lines)
    expect(drawn()).toEqual([...printed, PROMPT])

    state.slotRows = 50
    act(() => ro.cb!([{ contentRect: { width: 800, height: 800 } }]))
    await settle()
    expect((state.terminal as XTerm).rows).toBe(50)
    expect(drawn()).toEqual([...printed, PROMPT])
  })

  it('a slot of 50 rows attaches to a console of 36: every printed line is there once', async () => {
    // The history of a console that redrew its screen once: these bytes address the rows of a screen of 36.
    await attach(50, console => lines + console.redraw())
    expect((state.terminal as XTerm).rows).toBe(50)
    expect(drawn()).toEqual([...printed, PROMPT])
  })
})

describe('another incarnation: nothing of the one before is on its screen', () => {
  const text = (s: string) => new TextEncoder().encode(s)
  it.each<[string, Uint8Array]>([
    ['a whole line', text('old line\r\n')],
    ['the middle of a CSI sequence', text('old line\x1b[3')],
    ['the middle of an OSC string', text('old line\x1b]0;tit')],
    ['the middle of a character', new Uint8Array([0x6f, 0x6c, 0x64, 0xe2, 0x94])],
  ])('bytes of before that still wait and end in %s', async (_what, before) => {
    await attach(36, () => lines)
    act(() => {
      writeBytes(before)
      state.onReset!()
      state.onReplayStart!({ cols: COLS, rows: 36, conpty: true })
      // An unfinished CSI sequence would take the first letter for its end.
      write('my replay')
      state.onState!('live')
    })
    await settle()
    expect(drawn()).toEqual(['my replay'])
  })
})

describe('a size change that throws leaves the terminal writing', () => {
  it('in the step', async () => {
    const said = vi.spyOn(console, 'error').mockImplementation(() => {})
    await attach(36, () => lines)
    state.fit = () => {
      throw new Error('fit boom')
    }
    act(() => ro.cb!([{ contentRect: { width: 800, height: 800 } }]))
    await settle()
    write(' still here')
    await settle()
    expect(drawn()).toContain(`${PROMPT} still here`)
    expect(said).toHaveBeenCalledTimes(1)
  })

  it.each([
    ['before', () => state.onReplayStart!({ cols: 80.5, rows: 36, conpty: true })],
    ['inside', () => state.onReplaySize!(80.5, 36)],
  ])('in the resize %s a replay', async (_where, resize) => {
    const said = vi.spyOn(console, 'error').mockImplementation(() => {})
    await attach(36, () => lines)
    // xterm refuses a size that is not whole.
    act(resize)
    write(' still here')
    await settle()
    expect(drawn()).toContain(`${PROMPT} still here`)
    expect(said).toHaveBeenCalledTimes(1)
  })
})
