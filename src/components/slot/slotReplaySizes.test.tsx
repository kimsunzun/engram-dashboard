// A history that holds size changes, drawn anew: from the replay marker through the real ProtocolClient into the lines of a real xterm (ADR-0567).
// The shell is a stand-in that hands over what a daemon kept: the output frames and the sizes they were written at. xterm is not opened (jsdom draws nothing), so `fit()` is replaced by
// "resize to the slot".
// Not covered: a real console.

import type { Terminal as XTerm } from '@xterm/xterm'
import { act, cleanup, render } from '@testing-library/react'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'

import type { ConnectionState } from '../../api/agentClient'
import { ProtocolClient } from '../../api/protocolClient'
import type { InboundMessage, Transport } from '../../api/transport'

globalThis.ResizeObserver = class {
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

const holder = vi.hoisted(() => ({ client: null as unknown as Record<string, unknown> }))
vi.mock('../../api/clientFactory', () => ({
  agentClient: new Proxy(
    {},
    {
      get(_t, prop: string) {
        const value = holder.client[prop]
        return typeof value === 'function' ? (value as (...a: unknown[]) => unknown).bind(holder.client) : value
      },
    },
  ),
  getAgentClient: vi.fn(),
}))

const AGENT = 'agent-1'
const store = vi.hoisted(() => ({ agents: [] as unknown[], agentsLoaded: true }))
vi.mock('../../store/agentStore', () => ({
  useAgentStore: (selector: (s: typeof store) => unknown) => selector(store),
}))

const state = vi.hoisted(() => ({ terminal: null as unknown, slot: { cols: 80, rows: 36 } }))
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
      this.terminal?.resize(state.slot.cols, state.slot.rows)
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

import { Terminal } from '@xterm/xterm'
import TerminalSlot from './TerminalSlot'

const EPOCH = 7
const PROMPT = 'PS>'
const encode = (text: string) => new TextEncoder().encode(text)

/** What the daemon keeps of one terminal: its frames, numbered from 0, and from which one on which size holds. */
class History {
  readonly frames: string[] = []
  readonly sizes: Array<{ from_seq: number; cols: number; rows: number }>
  constructor(cols: number, rows: number) {
    this.sizes = [{ from_seq: 0, cols, rows }]
  }
  write(text: string): this {
    this.frames.push(text)
    return this
  }
  /** The console's answer to a new size: it writes its screen — the last `shown` of `lines` — again from the top row and clears what is below. */
  resize(cols: number, rows: number, lines: string[], shown: number): this {
    this.sizes.push({ from_seq: this.frames.length, cols, rows })
    const screen = lines.slice(-shown)
    const all = Array.from({ length: rows }, (_, i) => `${screen[i] ?? ''}\x1b[K`)
    return this.write(`\x1b[H${all.join('\r\n')}\x1b[${screen.length};${screen[screen.length - 1].length + 1}H`)
  }
  get size() {
    const { cols, rows } = this.sizes[this.sizes.length - 1]
    return { cols, rows }
  }
}

class ShellStandIn implements Transport {
  readonly connectionState: ConnectionState = 'connected'
  readonly connectionBand = null
  readonly sent: Array<Record<string, unknown>> = []
  private gen = 0n
  private cb: ((m: InboundMessage) => void) | null = null
  onConnectionStateChange(cb: (s: ConnectionState) => void) {
    cb('connected')
    return () => {}
  }
  onMessage(cb: (m: InboundMessage) => void) {
    this.cb = cb
    return () => {}
  }
  send(payload: unknown): void {
    this.sent.push(payload as Record<string, unknown>)
  }
  ensureReady = () => Promise.resolve()
  start = () => Promise.resolve()
  close(): void {}
  requestReplay = () => Promise.resolve(++this.gen)
  getUsageSnapshot = () => Promise.resolve({ socketEpoch: 0, snapshots: [] })
  getCachedPeerState = () => Promise.resolve(null)
  getCachedPeerAgents = () => Promise.resolve(null)
  getCachedTerminals = () => Promise.resolve(null)

  replay(history: History): void {
    history.frames.forEach((text, seq) => this.cb!({ kind: 'output', tag: 0, agentId: AGENT, epoch: EPOCH, seq, bytes: encode(text) }))
    this.cb!({
      kind: 'replayBoundary',
      agentId: AGENT,
      epoch: EPOCH,
      gen: this.gen,
      truncated: false,
      failed: false,
      continuesConversation: false,
      replayFrom: 0,
      pty: { ...history.size, conpty: true },
      ptySizes: history.sizes,
    })
  }
  /** The sizes sent to the agent's terminal. */
  get resizes() {
    return this.sent.filter(m => 'Resize' in m).map(m => m.Resize as { cols: number; rows: number })
  }
}

const rowsOf = (terminal: XTerm): string[] => {
  const { active } = terminal.buffer
  return Array.from({ length: active.length }, (_, i) => active.getLine(i)!.translateToString(true))
}
const drawn = () => rowsOf(state.terminal as XTerm).filter(l => l !== '')
/** Every timer runs out: xterm's parser and what waits for it. */
const settle = () => act(async () => void (await vi.runAllTimersAsync()))

let shell: ShellStandIn

/** A slot of this size opens on the agent and its history is replayed into it. */
async function open(history: History, slot: { cols: number; rows: number }): Promise<void> {
  state.slot = slot
  render(<TerminalSlot viewId="v1" agentId={AGENT} />)
  act(() => io.cb!([{ isIntersecting: true, intersectionRatio: 1 }]))
  await act(async () => {
    await Promise.resolve()
    await Promise.resolve()
  })
  act(() => shell.replay(history))
  await settle()
}

/** The screen of a view that was open all the time: each size reached it behind the bytes written before. */
async function live(history: History): Promise<string[]> {
  const terminal = new Terminal({ ...history.sizes[0], windowsPty: { backend: 'conpty', buildNumber: 21376 } }) as XTerm
  history.frames.forEach((text, seq) => {
    const size = history.sizes.find(s => s.from_seq === seq && seq > 0)
    if (size) terminal.write('', () => terminal.resize(size.cols, size.rows))
    terminal.write(encode(text))
  })
  await settle()
  return rowsOf(terminal)
}

beforeEach(() => {
  vi.useFakeTimers()
  shell = new ShellStandIn()
  store.agents = [{ id: AGENT, cwd: 'C:/x', status: { type: 'Running' }, cols: 80, rows: 24, epoch: EPOCH }]
  holder.client = new ProtocolClient(shell) as unknown as Record<string, unknown>
})
afterEach(() => {
  cleanup()
  vi.useRealTimers()
  vi.restoreAllMocks()
})

describe('a replay loses no line of a history whose size changed', () => {
  const printed = Array.from({ length: 120 }, (_, i) => `line ${i + 1}`)
  const lines = [...printed, PROMPT]
  const text = lines.join('\r\n')

  it.each([
    ['a page reload', { cols: 80, rows: 50 }],
    ['another slot, lower', { cols: 80, rows: 40 }],
    ['another slot, wider', { cols: 120, rows: 50 }],
  ])('rows grown from 36 to 50, drawn by %s', async (_what, slot) => {
    await open(new History(80, 36).write(text).resize(80, 50, lines, 36), slot)
    expect(drawn()).toEqual(lines)
    expect(shell.resizes).toMatchObject([slot])
  })

  it('rows 50 to 36 and back', async () => {
    const history = new History(80, 50).write(text).resize(80, 36, lines, 36).resize(80, 50, lines, 36)
    await open(history, { cols: 80, rows: 50 })
    expect(drawn()).toEqual(lines)
  })

  it('what is written behind the change stands below it', async () => {
    const history = new History(80, 36).write(text).resize(80, 50, lines, 36).write('dir\r\nafter')
    await open(history, { cols: 80, rows: 50 })
    expect(drawn()).toEqual([...printed, `${PROMPT}dir`, 'after'])
  })
})

describe('a replay ends with the screen of a view that was open all the time', () => {
  // Wider than 80 columns: each line stands on two rows until the terminal grows.
  const lines = [...Array.from({ length: 120 }, (_, i) => `line ${i + 1} `.padEnd(100, 'x')), PROMPT]
  it.each([
    ['columns and rows', new History(80, 36).write(lines.join('\r\n')).resize(160, 50, lines, 18)],
    ['columns down and up', new History(120, 36).write(lines.join('\r\n')).resize(60, 36, lines, 18).resize(120, 36, lines, 18)],
  ])('%s', async (_what, history) => {
    const expected = await live(history)
    await open(history, history.size)
    expect(rowsOf(state.terminal as XTerm)).toEqual(expected)
  })
})
