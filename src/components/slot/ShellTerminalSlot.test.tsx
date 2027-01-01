// A plain terminal in its slot (ADR-0603), through the real client to the real slot: what it shows in every state of the daemon's list, the lines under a program
//   that is gone, Enter, and what is typed while nothing runs.
// The terminal's parser is the real one; its text is written into the page (`slotDaemonRestart.test.tsx`). Virtual time: xterm parses in timers.

import type { Terminal as XTerm } from '@xterm/xterm'
import { act, cleanup, render } from '@testing-library/react'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'

import type { ConnectionState } from '../../api/agentClient'
import { ProtocolClient } from '../../api/protocolClient'
import type { InboundMessage, Transport } from '../../api/transport'
import type { TerminalInfo } from '../../api/types'

const holder = vi.hoisted(() => ({ client: null as unknown as Record<string, unknown>, terminal: null as unknown }))
vi.mock('../../api/clientFactory', () => ({
  agentClient: new Proxy(
    {},
    {
      get(_t, prop: string) {
        const v = holder.client[prop]
        return typeof v === 'function' ? (v as (...a: unknown[]) => unknown).bind(holder.client) : v
      },
    },
  ),
  getAgentClient: vi.fn(),
}))
vi.mock('@xterm/xterm', async importActual => {
  const actual = await importActual<typeof import('@xterm/xterm')>()
  const { terminalBufferText } = await import('./terminalBufferText')
  return {
    Terminal: class extends actual.Terminal {
      constructor(options?: ConstructorParameters<typeof actual.Terminal>[0]) {
        super(options)
        holder.terminal = this
      }
      open(parent: HTMLElement): void {
        const screen = parent.appendChild(document.createElement('div'))
        screen.dataset.screen = ''
        this.onWriteParsed(() => {
          screen.textContent = terminalBufferText(this)
        })
      }
    },
  }
})
vi.mock('@xterm/addon-fit', () => ({
  FitAddon: class {
    activate() {}
    dispose() {}
    fit() {}
  },
}))
vi.mock('@xterm/addon-webgl', () => ({ WebglAddon: class {} }))
vi.mock('@xterm/xterm/css/xterm.css', () => ({}))

import { setLanguage } from '../../i18n'
import { useTerminalStore } from '../../store/terminalStore'
import ShellTerminalSlot from './ShellTerminalSlot'

const ID = 'aaaaaaaa-0000-0000-0000-000000000001'
const ENDED = '[process exited with code 1 (0x00000001)]'
const ENTER = 'Press Enter to restart.'

class FakeTransport implements Transport {
  private _state: ConnectionState = 'connected'
  private stateCbs = new Set<(s: ConnectionState) => void>()
  private msgCb: ((m: InboundMessage) => void) | null = null
  private gen = 0n
  private rev = 0
  private socket = 1
  sent: Record<string, Record<string, unknown>>[] = []
  readonly connectionBand = null

  get connectionState(): ConnectionState {
    return this._state
  }
  onConnectionStateChange(cb: (s: ConnectionState) => void): () => void {
    this.stateCbs.add(cb)
    cb(this._state)
    return () => this.stateCbs.delete(cb)
  }
  onMessage(cb: (m: InboundMessage) => void): () => void {
    this.msgCb = cb
    return () => {}
  }
  send(payload: unknown): void {
    this.sent.push(payload as Record<string, Record<string, unknown>>)
  }
  ensureReady(): Promise<void> {
    return this._state === 'connected' ? Promise.resolve() : Promise.reject(new Error('daemon down'))
  }
  start = () => Promise.resolve()
  close = () => {}
  getCachedPeerState = () => Promise.resolve(null)
  getCachedPeerAgents = () => Promise.resolve(null)
  getCachedTerminals = () => Promise.resolve(null)
  getUsageSnapshot = () => Promise.resolve({ socketEpoch: 0, snapshots: [] })
  requestReplay(): Promise<bigint> {
    return Promise.resolve(++this.gen)
  }

  replaysAsked = () => Number(this.gen)
  setState(s: ConnectionState): void {
    this._state = s
    if (s === 'connected') this.socket += 1
    act(() => this.stateCbs.forEach(cb => cb(s)))
  }
  control(event: Record<string, unknown>): void {
    act(() => this.msgCb!({ kind: 'control', event }))
  }
  /** The daemon's list: this terminal in `state`, or without it. */
  list(state: TerminalInfo['state'] | null, size = { cols: 80, rows: 24 }): void {
    const terminals = state === null ? [] : [{ id: ID, shell: 'PowerShell', cwd: 'C:/home', ...size, opened_at: 0, state }]
    this.control({ TerminalListUpdated: { socketEpoch: this.socket, rev: ++this.rev, terminals } })
  }
  output(epoch: number, seq: number, text: string): void {
    act(() => this.msgCb!({ kind: 'output', tag: 0, agentId: ID, epoch, seq, bytes: new TextEncoder().encode(text) }))
  }
  /** The whole output of incarnation `epoch` as the answer to the last replay asked for. */
  replay(epoch: number, text: string): void {
    this.output(epoch, 0, text)
    act(() =>
      this.msgCb!({
        kind: 'replayBoundary',
        agentId: ID,
        epoch,
        gen: this.gen,
        truncated: false,
        failed: false,
        continuesConversation: false,
        replayFrom: 0,
        pty: null,
        ptySizes: [],
      }),
    )
  }
  started = (): Record<string, unknown>[] => this.sent.filter(command => 'StartTerminal' in command).map(command => command.StartTerminal)
}

let t: FakeTransport
let client: ProtocolClient
const drawn = () => act(async () => void (await vi.advanceTimersByTimeAsync(50)))
const text = () => document.querySelector('[data-screen]')!.textContent
const veil = () => document.querySelector('[data-slot-dead="1"]')
const press = (data: string) => act(async () => (holder.terminal as XTerm).input(data))
const mount = async () => {
  const view = render(<ShellTerminalSlot viewId="s1" terminalId={ID} shell="PowerShell" />)
  await drawn()
  return view
}
/** It ran as incarnation 7, printed `output` and ended with `code`. */
async function endedWith(code: number | null, output = 'PS> exit 1'): Promise<void> {
  t.list({ type: 'Running', epoch: 7 })
  await mount()
  t.replay(7, output)
  await drawn()
  t.list({ type: 'Ended', epoch: 7, code })
  await drawn()
}

beforeEach(() => {
  vi.useFakeTimers()
  vi.stubGlobal('ResizeObserver', class { observe() {} unobserve() {} disconnect() {} })
  vi.stubGlobal('IntersectionObserver', class { observe() {} disconnect() {} })
  vi.spyOn(HTMLCanvasElement.prototype, 'getContext').mockReturnValue(null)
  t = new FakeTransport()
  client = new ProtocolClient(t)
  holder.client = client as unknown as Record<string, unknown>
  useTerminalStore.setState({ terminals: [], loaded: false })
  client.onTerminalListUpdated(terminals => useTerminalStore.getState().setTerminals(terminals))
})
afterEach(() => {
  cleanup()
  client.close()
  setLanguage('en')
  vi.useRealTimers()
  vi.unstubAllGlobals()
  vi.restoreAllMocks()
})

describe('a running one', () => {
  it('shows its output and sends what is typed; it is no agent for the keys', async () => {
    t.list({ type: 'Running', epoch: 7 })
    await mount()
    t.replay(7, 'PS C:> ')
    await drawn()
    expect([text(), veil()]).toEqual(['PS C:>', null])
    await press('ls\r')
    expect(t.sent).toMatchObject([{ WriteStdin: { agent_id: ID, data: [108, 115, 13] } }])
    expect(document.querySelector('[data-agent-id]')).toBeNull()
  })

  it('is covered while the daemon is away, and nothing is typed or started then', async () => {
    t.list({ type: 'Running', epoch: 7 })
    await mount()
    t.replay(7, 'PS C:> ')
    await drawn()
    t.setState('reconnecting')
    await press('ls\r')
    expect([text(), veil() !== null, t.sent]).toEqual(['PS C:>', true, []])
    // The app was away and the terminal went on.
    t.setState('connected')
    expect(veil()).not.toBeNull()
    t.list({ type: 'Running', epoch: 7 })
    await act(async () => {})
    t.replay(7, 'PS C:> ')
    expect(veil()).toBeNull()
  })
})

describe('one that ended with an error', () => {
  it('keeps its screen with the two grey lines under it, which its program does not get; only Enter starts it again, after that end', async () => {
    await endedWith(1)
    expect([text(), veil()]).toEqual([`PS> exit 1\n${ENDED}\n${ENTER}`, null])
    const grey = (holder.terminal as XTerm).buffer.active.getLine(1)!.getCell(0)!
    expect([grey.isFgRGB(), grey.getFgColor()]).toEqual([true, 0xa9a9a9])
    await press('ls')
    await press('\x03')
    expect(t.sent).toEqual([])
    await press('\r')
    expect(t.sent).toMatchObject([{ StartTerminal: { id: ID, after_epoch: 7 } }])
    expect(t.started()).toHaveLength(1)
  })

  it('started again the old text goes when the new shell has printed', async () => {
    await endedWith(1)
    t.list({ type: 'Running', epoch: 8 })
    await drawn()
    expect(text()).toContain(ENTER)
    t.replay(8, 'PS C:> ')
    await drawn()
    expect(text()).toBe('PS C:>')
    await press('\r')
    expect(t.sent).toMatchObject([{ WriteStdin: {} }])
  })

  it.each([
    [-1073741510, '[process exited with code 3221225786 (0xc000013a)]'],
    [null, '[process exited]'],
  ])('code %s reads %s', async (code, line) => {
    await endedWith(code)
    expect(text()).toBe(`PS> exit 1\n${line}\n${ENTER}`)
  })

  it('the lines stand under the last text wherever the program left the cursor and its scroll region', async () => {
    await endedWith(1, 'one\r\ntwo\r\nthree\x1b[1;2r\x1b[1;1H')
    expect(text()).toBe(`one\ntwo\nthree\n${ENDED}\n${ENTER}`)
  })

  it('output that comes after the list said so goes above them', async () => {
    await endedWith(1, 'almost ')
    t.output(7, 1, 'done')
    await drawn()
    t.replay(7, 'almost done')
    await drawn()
    expect(text()).toBe(`almost done\n${ENDED}\n${ENTER}`)
  })

  it('so does output that comes with a replay that only goes on from there, after a reconnect and after output was cut off', async () => {
    await endedWith(1, 'one')
    t.setState('reconnecting')
    t.setState('connected')
    t.list({ type: 'Ended', epoch: 7, code: 1 })
    await act(async () => {})
    t.output(7, 1, ' two')
    t.replay(7, 'one')
    await act(async () => {})
    t.output(7, 1, ' two')
    t.replay(7, 'one')
    await drawn()
    expect(text()).toBe(`one two\n${ENDED}\n${ENTER}`)

    t.control({ OutputLost: { agent_id: ID } })
    await act(async () => {})
    for (let replays = 0; replays < 2; replays += 1) {
      t.output(7, 1, ' two')
      t.output(7, 2, ' three')
      t.replay(7, 'one')
      await act(async () => {})
    }
    await drawn()
    expect(text()).toBe(`one two three\n${ENDED}\n${ENTER}`)
    const asked = t.replaysAsked()
    await drawn()
    expect(t.replaysAsked()).toBe(asked)
  })

  it('the lines follow the language', async () => {
    await endedWith(1)
    act(() => setLanguage('ko'))
    await act(async () => {})
    t.replay(7, 'PS> exit 1')
    await drawn()
    expect(text()).toBe('PS> exit 1\n[프로세스가 종료되었습니다. 코드 1 (0x00000001)]\nEnter 키를 누르면 다시 시작합니다.') // hangul-ok
  })

  it('a slot mounted after the end draws the same', async () => {
    t.list({ type: 'Ended', epoch: 7, code: 1 })
    await mount()
    expect(veil()).toBeNull()
    t.replay(7, 'PS> exit 1')
    await drawn()
    expect(text()).toBe(`PS> exit 1\n${ENDED}\n${ENTER}`)
  })

  it('a start the daemon refuses is told under them, and Enter tries again', async () => {
    const warn = vi.spyOn(console, 'warn').mockImplementation(() => {})
    await endedWith(1)
    await press('\r')
    t.control({ Error: { request_id: t.started()[0].request_id, message: 'the daemon is stopping' } })
    await act(async () => {})
    t.replay(7, 'PS> exit 1')
    await drawn()
    expect(text()).toBe(`PS> exit 1\n${ENDED}\nthe daemon is stopping\n${ENTER}`)
    await press('\r')
    expect(t.started()).toHaveLength(2)
    expect(warn).toHaveBeenCalled()
  })
})

describe('one that could not start', () => {
  it('shows the reason and the way to try again, control characters made readable; no replay is asked for', async () => {
    t.list({ type: 'Failed', reason: 'folder not found: C:/gone\x1b[2J' })
    await mount()
    expect([text(), veil(), t.replaysAsked()]).toEqual([`folder not found: C:/gone\\x1b[2J\n${ENTER}`, null, 0])
    await press('\r')
    expect(t.started()).toMatchObject([{ id: ID }])
    expect(t.started()[0]).not.toHaveProperty('after_epoch')
    t.list({ type: 'Running', epoch: 8 })
    await act(async () => {})
    t.replay(8, 'PS C:> ')
    await drawn()
    expect(text()).toBe('PS C:>')
  })

  it('a restart that fails takes the place of the old screen', async () => {
    await endedWith(1)
    t.list({ type: 'Failed', reason: 'pwsh.exe not found' })
    await drawn()
    expect(text()).toBe(`pwsh.exe not found\n${ENTER}`)
  })
})

describe('one that the daemon knows from before it was started again', () => {
  it('is started when its slot is mounted, covered until it runs', async () => {
    t.list({ type: 'Stored' })
    await mount()
    expect(t.started()).toMatchObject([{ id: ID }])
    expect(t.started()[0]).not.toHaveProperty('after_epoch')
    expect(veil()).not.toBeNull()
    await press('\r')
    expect(t.sent).toHaveLength(1)
    t.list({ type: 'Running', epoch: 8 })
    expect(veil()).toBeNull()
  })

  it('so is the one in a slot that saw the daemon go', async () => {
    t.list({ type: 'Running', epoch: 7 })
    await mount()
    t.replay(7, 'old text')
    await drawn()
    t.setState('down')
    t.setState('connected')
    expect(t.started()).toEqual([])
    t.list({ type: 'Stored' })
    await act(async () => {})
    expect(t.started()).toHaveLength(1)
    t.list({ type: 'Running', epoch: 8 })
    await act(async () => {})
    t.replay(8, 'PS C:> ')
    await drawn()
    expect(text()).toBe('PS C:>')
  })

  it('a start that is refused says so instead of a cover that stays', async () => {
    vi.spyOn(console, 'warn').mockImplementation(() => {})
    t.list({ type: 'Stored' })
    await mount()
    t.control({ Error: { request_id: t.started()[0].request_id, message: 'the daemon is stopping' } })
    await act(async () => {})
    await drawn()
    expect([text(), veil()]).toEqual([`the daemon is stopping\n${ENTER}`, null])
    await press('\r')
    expect(t.started()).toHaveLength(2)
  })
})

describe('on a phone', () => {
  const sized = (cols: number, rows: number, state: TerminalInfo['state'] = { type: 'Running', epoch: 7 }) => t.list(state, { cols, rows })
  const size = () => {
    const { cols, rows } = holder.terminal as XTerm
    return [cols, rows]
  }
  beforeEach(() => {
    document.documentElement.dataset.device = 'phone'
  })
  afterEach(() => {
    delete document.documentElement.dataset.device
  })

  it('it is drawn at the size of the list and follows it with all of the output again; it sends no size; what is typed goes out', async () => {
    sized(120, 40)
    await mount()
    t.replay(7, 'PS C:> ')
    await drawn()
    expect([size(), text()]).toEqual([[120, 40], 'PS C:>'])
    const asked = t.replaysAsked()
    sized(90, 30)
    await act(async () => {})
    expect(t.replaysAsked()).toBe(asked + 1)
    t.replay(7, 'PS C:> dir')
    await drawn()
    expect([size(), text()]).toEqual([[90, 30], 'PS C:> dir'])
    expect(t.sent).toEqual([])
    await press('ls\r')
    expect(t.sent).toMatchObject([{ WriteStdin: { agent_id: ID, data: [108, 115, 13] } }])
  })

  it('one that ended with an error starts again at Enter', async () => {
    sized(120, 40)
    await mount()
    t.replay(7, 'PS> exit 1')
    await drawn()
    sized(120, 40, { type: 'Ended', epoch: 7, code: 1 })
    await drawn()
    expect(text()).toBe(`PS> exit 1\n${ENDED}\n${ENTER}`)
    await press('\r')
    expect(t.sent).toMatchObject([{ StartTerminal: { id: ID, after_epoch: 7 } }])
  })
})

it('one that is gone is covered until the shell empties its slot', async () => {
  t.list({ type: 'Running', epoch: 7 })
  await mount()
  t.replay(7, 'PS C:> ')
  t.list(null)
  await drawn()
  expect(veil()).not.toBeNull()
  await press('\r')
  expect(t.sent).toEqual([])
})
