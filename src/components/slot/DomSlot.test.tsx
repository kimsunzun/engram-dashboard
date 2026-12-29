// DomSlot agent-absent display (ADR-0148 decisions 1~3).
//
// ★Why this slot needs it too★: DomSlot is a read-only slot for observation with no input path, but the absent curtain is
//   its only status surface. The real outcome of a kill is that the reaper collects the session and **removes it from the registry**, so
//   deciding by status alone would make the curtain vanish at that moment and a dead slot would look alive.
//
// Strategy: stub clientFactory and agentStore with the same pattern as slotTagGate.test.tsx (subscriptions are no-ops).

import { act, cleanup, fireEvent, render } from '@testing-library/react'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'

// jsdom does not provide ResizeObserver — the Radix ScrollArea internals that DomSlot uses refer to it.
globalThis.ResizeObserver ||= class {
  observe() {}
  unobserve() {}
  disconnect() {}
} as unknown as typeof ResizeObserver

vi.mock('../../api/clientFactory', () => ({
  agentClient: {
    subscribeOutput: vi.fn(async () => ({ unsubscribe: vi.fn() })),
    writeStdin: vi.fn(async () => undefined),
    resizePty: vi.fn(async () => undefined),
    replayView: vi.fn(),
    connectionState: 'connected',
    // Connection state surface — the slot reads it to decide the absent curtain (one notification on registration + returns a disposer).
    onConnectionStateChange: (cb: (s: string) => void) => {
      cb('connected')
      return () => {}
    },
  },
  getAgentClient: vi.fn(),
}))

const agentStoreState = vi.hoisted(() => ({ agents: [] as unknown[], agentsLoaded: false }))
vi.mock('../../store/agentStore', () => ({
  useAgentStore: (selector: (s: typeof agentStoreState) => unknown) => selector(agentStoreState),
}))

import { Terminal } from '@xterm/xterm'

import DomSlot from './DomSlot'
import { agentClient } from '../../api/clientFactory'
import type { ViewPhase } from '../../api/agentClient'
import { FRAME_TAG_STRUCTURED_EVENT, FRAME_TAG_TERMINAL_BYTES } from '../../api/wsFrame'
import { CMD_LONG_LINES_THEN_ROWS_GROWN, POWERSHELL_PROMPT_REDRAWN, type ConsolePart } from './testing/consoleRecordings'
import { getFollow } from './scrollFollow/followRegistry'

const AGENT = 'aaaa-bbbb-cccc-dddd'

/** Flushes the subscription-registration microtask. */
async function flush(): Promise<void> {
  await Promise.resolve()
  await Promise.resolve()
}

beforeEach(() => {
  agentStoreState.agents = []
  agentStoreState.agentsLoaded = false
  vi.mocked(agentClient.writeStdin).mockClear()
  vi.mocked(agentClient.resizePty).mockClear()
  vi.mocked(agentClient.replayView).mockClear()
})

afterEach(() => {
  cleanup()
  vi.restoreAllMocks()
})

function veil(): HTMLElement | null {
  return document.querySelector('[data-slot-dead="1"]')
}

describe('DomSlot — agent absence display (ADR-0148 decisions 1~3)', () => {
  it('if an agent cannot be resolved after the roster is received it raises the absence veil', async () => {
    agentStoreState.agentsLoaded = true
    render(<DomSlot viewId="v1" agentId={AGENT} />)
    await flush()

    expect(veil()).not.toBeNull()
  })

  it('the span where the roster is not yet received is not seen as absent', async () => {
    agentStoreState.agentsLoaded = false
    render(<DomSlot viewId="v1" agentId={AGENT} />)
    await flush()

    expect(veil()).toBeNull()
  })

  // ★Do not leave the reason as text (user decision 2026-08-20)★: the old badge wrote `Failed: <message>` as is.
  //   Now the three slots speak with a single symbol only — this assertion is the regression net for that decision.
  it('even when found in a terminal state it does not write the reason as text (symbol only)', async () => {
    agentStoreState.agentsLoaded = true
    agentStoreState.agents = [
      { id: AGENT, cwd: 'C:/x', status: { type: 'Failed', message: 'boom' } },
    ]
    render(<DomSlot viewId="v1" agentId={AGENT} />)
    await flush()

    const v = veil()
    expect(v).not.toBeNull()
    expect(v!.textContent).toBe('')
    expect(v!.querySelector('svg')).not.toBeNull()
  })
})

// The text is what a real xterm holds, never opened here or in the app. Virtual time: xterm parses in timers, and the text is drawn by one.
describe('DomSlot — terminal text', () => {
  beforeEach(() => void vi.useFakeTimers())
  afterEach(() => {
    cleanup()
    vi.useRealTimers()
  })

  /** What the slot gave to its latest subscription. */
  const handlers = () => {
    const calls = vi.mocked(agentClient.subscribeOutput).mock.calls
    const [, , onChunk, onState, onReset, onReplayStart, onReplaySize] = calls[calls.length - 1]
    return { onChunk, onState: onState!, onReset: onReset!, onReplayStart: onReplayStart!, onReplaySize: onReplaySize! }
  }
  const shown = () => document.querySelector('[data-dom-mode="1"]')?.textContent ?? ''
  /** Every timer runs out: xterm's parser and the drawing of the text. */
  const settle = () => act(async () => void (await vi.runAllTimersAsync()))
  let seq = 0
  const send = (data: string | Uint8Array, tag = FRAME_TAG_TERMINAL_BYTES) =>
    act(() => handlers().onChunk({ seq: seq++, tag, bytes: typeof data === 'string' ? new TextEncoder().encode(data) : data }))
  const feed = async (...chunks: string[]): Promise<string> => {
    for (const chunk of chunks) send(chunk)
    await settle()
    return shown()
  }
  const listed = (cols: number, rows: number) => ({ id: AGENT, cwd: 'C:/x', status: { type: 'Running' }, cols, rows })
  const mount = async () => {
    const view = render(<DomSlot viewId="v1" agentId={AGENT} />)
    await act(flush)
    seq = 0
    return view
  }
  /** A replay: cleared, the console it was written on, the parts in order. */
  const replay = async (parts: ConsolePart[]): Promise<string[]> => {
    act(() => {
      handlers().onReset()
      handlers().onReplayStart({ cols: parts[0].cols, rows: parts[0].rows, conpty: true })
    })
    seq = 0
    parts.forEach(({ cols, rows, text }, i) => {
      if (i > 0) act(() => handlers().onReplaySize(cols, rows))
      // In pieces that end anywhere, as the console sends them.
      for (let at = 0; at < text.length; at += 97) send(text.slice(at, at + 97))
    })
    act(() => handlers().onState('live'))
    await settle()
    return shown().split('\n')
  }
  const numbers = (from: number, to: number) => Array.from({ length: to - from + 1 }, (_, i) => String(from + i).padStart(3, '0'))
  const printed = (lines: string[]) => lines.flatMap(line => /^L(\d{3}) [a-z ]+\. E\1$|^L(\d{3}) [a-z ]+ E\2$/.exec(line)?.slice(1).find(Boolean) ?? [])

  it('shows a short last block that follows a finished sequence', async () => {
    await mount()
    expect(await feed('\x1b[32mok\x1b[0m done')).toBe('ok done')
  })

  it('shows a cursor-forward move as the blanks it stands for', async () => {
    await mount()
    expect(await feed('Name\x1b[4CState\x1b[2', 'Cup\x1b[0m')).toBe('Name    State  up')
  })

  // T-356
  it('a prompt line that the console draws again while a command is typed stands once', async () => {
    await mount()
    const lines = await replay(POWERSHELL_PROMPT_REDRAWN)
    expect(lines[0]).toBe('PS C:\\> gc $env:LF')
    expect(printed(lines)).toEqual([...numbers(1, 4), ...numbers(85, 120)])
    expect(lines.slice(-3)).toEqual(['PS C:\\> echo hi-after', 'hi-after', 'PS C:\\>'])
    expect(lines).toHaveLength(1 + 40 + 3)
  })

  // T-356 · ADR-0567
  it('a line wider than the console is one line, and a screen written anew for another size is there once', async () => {
    await mount()
    const lines = await replay(CMD_LONG_LINES_THEN_ROWS_GROWN)
    expect(lines.slice(0, 4)).toEqual(['Microsoft Windows [Version 10.0.26200.8875]', '(c) Microsoft Corporation. All rights reserved.', '', 'C:\\>type %LF%'])
    expect(printed(lines)).toEqual([...numbers(1, 32), ...numbers(93, 120)])
    expect(lines).toContain('L028 ocean river ultra xenon alpha delta giant joker mango piano solar vivid yacht bravo E028')
    expect(lines).toContain('L120 input lemon ocean river ultra xenon alpha delta giant joker mango piano solar vivid E120')
    expect(lines.slice(-5)).toEqual(['', 'C:\\>echo hi-after', 'hi-after', '', 'C:\\>'])
    expect(lines).toHaveLength(4 + 60 + 5)
  })

  it('a wide character that does not fit the last cell of a row leaves no blank in the joined line; a blank that was written there stays', async () => {
    await mount()
    const wide = '\u{D55C}'
    const at = (cols: number, text: string) => [{ cols, rows: 5, text }]
    expect(await replay(at(10, 'a' + wide.repeat(6)))).toEqual(['a' + wide.repeat(6)])
    expect(await replay(at(10, 'abcdefghi ' + wide))).toEqual(['abcdefghi ' + wide])
  })

  it('a full-screen program shows its current screen only; what was there before comes back after it', async () => {
    await mount()
    expect(await feed('shell\r\n', '\x1b[?1049h\x1b[2J\x1b[Hframe 1', '\x1b[Hframe 2')).toBe('frame 2')
    expect(await feed('\x1b[?1049l$')).toBe('shell\n$')
  })

  // ADR-0564: the size the bytes were written for, not the one of the list, whose row on a PC keeps an old size.
  it('stays at the size the replay ended with, whatever the list says, and sends none', async () => {
    agentStoreState.agents = [listed(80, 24)]
    await mount()
    await replay([{ cols: 120, rows: 36, text: '\x1b[30;100Hx' }])
    expect(shown()).toBe('\n'.repeat(29) + ' '.repeat(99) + 'x')
    expect(await feed('\x1b[36;110Hy')).toBe('\n'.repeat(29) + ' '.repeat(99) + 'x' + '\n'.repeat(6) + ' '.repeat(109) + 'y')
    expect(agentClient.resizePty).not.toHaveBeenCalled()
    expect(agentClient.replayView).not.toHaveBeenCalled()
  })

  // ADR-0555: a phone's row is told of every change of the size.
  it('on a phone it takes the listed size once the replay is drawn, and sends none', async () => {
    document.documentElement.dataset.device = 'phone'
    try {
      agentStoreState.agents = [listed(20, 5)]
      await mount()
      await replay([{ cols: 120, rows: 36, text: 'a' }])
      expect(await feed('\x1b[3;110Hy')).toBe('a\n\n' + ' '.repeat(19) + 'y')
      expect(agentClient.resizePty).not.toHaveBeenCalled()
      expect(agentClient.replayView).not.toHaveBeenCalled()
    } finally {
      delete document.documentElement.dataset.device
    }
  })

  it('without facts of the console (an older daemon) it has the listed size, and a new listed size asks for everything again', async () => {
    agentStoreState.agents = [listed(10, 5)]
    const { rerender } = await mount()
    expect(await feed('\x1b[1;50Hx')).toBe(' '.repeat(9) + 'x')
    agentStoreState.agents = [listed(20, 5)]
    rerender(<DomSlot viewId="v1" agentId={AGENT} />)
    expect(vi.mocked(agentClient.replayView).mock.calls).toEqual([['v1']])
    await settle()
    expect(await feed('\x1b[2;50Hy')).toBe(' '.repeat(9) + 'x\n' + ' '.repeat(19) + 'y')
    expect(agentClient.resizePty).not.toHaveBeenCalled()
  })

  it('a question of the program is not answered: the slot is not the terminal, only a view of it', async () => {
    await mount()
    // Status, position, device attributes, window size, colour.
    expect(await feed('\x1b[5n\x1b[6n\x1b[c\x1b[>c\x1b[18t\x1b]11;?\x07ok')).toBe('ok')
    expect(agentClient.writeStdin).not.toHaveBeenCalled()
  })

  it('draws the text at most once in 16 ms, and the last text without waiting for more output', async () => {
    await mount()
    await settle()
    const pre = document.querySelector('[data-dom-mode="1"]')!
    const drawn: number[] = []
    const watch = new MutationObserver(() => drawn.push(Date.now()))
    watch.observe(pre, { childList: true, characterData: true, subtree: true })
    for (let i = 0; i < 60; i++) {
      send('line ' + i + '\r\n')
      await act(async () => void (await vi.advanceTimersByTimeAsync(1)))
    }
    await settle()
    watch.disconnect()
    expect(shown().split('\n')).toHaveLength(60)
    expect(drawn.length).toBeGreaterThan(1)
    drawn.slice(1).forEach((at, i) => expect(at - drawn[i]).toBeGreaterThanOrEqual(16))
  })

  it('the terminal goes with the slot, and with the agent it was made for', async () => {
    const dispose = vi.spyOn(Terminal.prototype, 'dispose')
    const { rerender, unmount } = await mount()
    await feed('of the first agent')
    rerender(<DomSlot viewId="v1" agentId="another" />)
    await act(flush)
    expect(shown()).toBe('')
    expect(dispose).toHaveBeenCalledTimes(1)
    seq = 0
    expect(await feed('of the second')).toBe('of the second')
    unmount()
    expect(dispose).toHaveBeenCalledTimes(2)
    expect(vi.getTimerCount()).toBe(0)
  })

  // FIX-1, S15/ADR-0045 — the gate of the terminal slot, on the text (slotTagGate.test.tsx).
  it('a chunk of tag1 (StructuredEvent JSON) is ignored, and the tag0 after it is drawn (one seq space)', async () => {
    await mount()
    send('{"kind":"TextDelta","text":"leak"}', FRAME_TAG_STRUCTURED_EVENT)
    await settle()
    expect(shown()).toBe('')
    expect(await feed('plain-output')).toBe('plain-output')
  })

  // Another incarnation numbers its frames from 0 again. Cleared on the screen only, every one of them is dropped; in the guard only, they pile up.
  it('when onReset comes it empties <pre> and refills everything as a single set', async () => {
    await mount()
    expect(await feed('old-output')).toBe('old-output')
    act(() => handlers().onReset())
    await settle()
    expect(shown()).toBe('')
    seq = 0
    expect(await feed('old-output')).toBe('old-output')
  })

  it.each<ViewPhase>(['detached', 'buffering', 'live', 'error'])("'%s' phase leaves the observed text and the guard as they are", async phase => {
    await mount()
    await feed('old-output')
    act(() => handlers().onState(phase))
    await settle()
    expect(shown()).toBe('old-output')
    seq = 0
    expect(await feed('dup')).toBe('old-output')
  })

  // What a chunk ends inside of belongs to its incarnation: a character (U+D55C = EC 95 9C, cut after two bytes) would put U+FFFD before the new
  //   replay, a sequence would swallow its first characters.
  it.each([
    ['character', new Uint8Array([0x6f, 0x6b, 0xec, 0x95])],
    ['sequence', new TextEncoder().encode('ok\x1b[')],
  ])('onReset ends an unfinished %s', async (_what, cut) => {
    await mount()
    send(cut)
    await settle()
    expect(shown()).toBe('ok')
    act(() => handlers().onReset())
    seq = 0
    expect(await feed('Hello')).toBe('Hello')
  })
})

// ★Scroll-follow wiring (ADR-0242 · TRD §2-1)★: the decision and the hook are measured by the scrollFollow/ tests. Here we only check that this slot
//   plugged the hook into the observation viewport and that clearing re-attaches it. There is no layout, so only the Radix Viewport is given geometry.
describe('DomSlot — scroll follow (ADR-0242)', () => {
  const tops = new WeakMap<Element, number>()
  const isViewport = (el: Element): boolean => el.hasAttribute('data-radix-scroll-area-viewport')

  beforeEach(() => {
    vi.spyOn(Element.prototype, 'scrollHeight', 'get').mockImplementation(function (this: Element) {
      return isViewport(this) ? 1000 : 0
    })
    vi.spyOn(Element.prototype, 'clientHeight', 'get').mockImplementation(function (this: Element) {
      return isViewport(this) ? 200 : 0
    })
    vi.spyOn(Element.prototype, 'scrollTop', 'get').mockImplementation(function (this: Element) {
      return tops.get(this) ?? 0
    })
    vi.spyOn(Element.prototype, 'scrollTop', 'set').mockImplementation(function (this: Element, v: number) {
      tops.set(this, v)
    })
  })

  const viewport = (): HTMLElement => document.querySelector('[data-radix-scroll-area-viewport]') as HTMLElement

  it('starts attached to the observation viewport and writes to the bottom · it goes into the handle map with that slot', async () => {
    render(<DomSlot viewId="v1" agentId={AGENT} />)
    await flush()
    expect(viewport().getAttribute('data-scroll-follow')).toBe('pinned')
    expect(viewport().scrollTop).toBe(800)
    expect(getFollow('v1')).toBeDefined()
  })

  it('clear (onReset) attaches again', async () => {
    render(<DomSlot viewId="v1" agentId={AGENT} />)
    await flush()
    fireEvent.wheel(viewport(), { deltaY: -40 })
    expect(viewport().getAttribute('data-scroll-follow')).toBe('free')

    const calls = vi.mocked(agentClient.subscribeOutput).mock.calls
    const onReset = calls[calls.length - 1][4]!
    act(() => onReset())
    expect(viewport().getAttribute('data-scroll-follow')).toBe('pinned')
  })
})
