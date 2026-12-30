// ADR-0475: a chat slot whose agent waits for its runtime adapter, and one whose preparing launch failed — drawn in the veil's place (SlotAbsenceCover).
// Same stub pattern as slotUnavailableVeil.test.tsx; the runtime store is the real one, fed by the mocked `runtimeStatus` and by `merge` (the push).

import { act, cleanup, fireEvent, render } from '@testing-library/react'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'

import type { OutputChunk, RuntimeReading, ViewPhase } from '../../api/agentClient'
import { FRAME_TAG_STRUCTURED_EVENT } from '../../api/wsFrame'
import type { RuntimeSnapshot } from '../../api/types'
import type { RuntimeEntry } from '../../../crates/engram-dashboard-protocol/bindings/RuntimeEntry'

globalThis.ResizeObserver ||= class {
  observe() {}
  unobserve() {}
  disconnect() {}
} as unknown as typeof ResizeObserver
globalThis.IntersectionObserver ||= class {
  observe() {}
  unobserve() {}
  disconnect() {}
  takeRecords() {
    return []
  }
} as unknown as typeof IntersectionObserver

const captured = vi.hoisted(() => ({
  onState: null as ((s: ViewPhase) => void) | null,
  onChunk: null as ((c: OutputChunk) => void) | null,
}))
const conn = vi.hoisted(() => ({
  state: 'connected' as 'connected' | 'reconnecting' | 'down',
  cbs: new Set<(s: string) => void>(),
}))
const client = vi.hoisted(() => ({
  runtimeStatus: vi.fn<() => Promise<RuntimeReading>>(),
  spawnProfile: vi.fn(async () => ({ id: 'a' })),
}))

vi.mock('../../api/clientFactory', () => ({
  agentClient: {
    subscribeOutput: vi.fn(async (_v: string, _a: string, onChunk: (c: OutputChunk) => void, onState?: (s: ViewPhase) => void) => {
      captured.onChunk = onChunk
      captured.onState = onState ?? null
      return { unsubscribe: vi.fn() }
    }),
    writeStdin: vi.fn(async () => undefined),
    listQueuedInputs: vi.fn(() => new Promise(() => {})),
    runtimeStatus: () => client.runtimeStatus(),
    spawnProfile: (...args: unknown[]) => client.spawnProfile(...(args as [])),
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
const refreshProfiles = vi.hoisted(() => vi.fn(async () => undefined))
vi.mock('../../store/eventBus', () => ({ refreshProfiles }))

const agentStoreState = vi.hoisted(() => ({
  agents: [] as unknown[],
  agentsLoaded: false,
  profiles: [] as unknown[],
}))
vi.mock('../../store/agentStore', () => ({
  useAgentStore: (selector: (s: typeof agentStoreState) => unknown) => selector(agentStoreState),
}))

import RichSlot from './RichSlot'
import { QUIET_MS } from './drawThrottle'
import { useRuntimeStore } from '../../store/runtimeStore'

const AGENT = 'aaaa-bbbb-cccc-dddd'
const RUNTIME = { plugin: 'claude', adapter: 'claude-agent-acp' }
const preparingAgent = { id: AGENT, cwd: 'C:/x', status: { type: 'Preparing', runtime: RUNTIME }, epoch: 4 }

function entry(state: RuntimeEntry['state'], extra: Partial<RuntimeEntry> = {}): RuntimeEntry {
  return { state, reason: null, url: null, path: null, bytes: null, total: null, ...extra }
}
function snapshot(revision: number, adapter: RuntimeEntry): RuntimeSnapshot {
  return { revision, node: entry('Ready'), adapters: [{ ...RUNTIME, entry: adapter }] }
}

const panel = () => document.querySelector<HTMLElement>('[data-runtime-preparing]')
const veil = () => document.querySelector('[data-slot-dead="1"]')
const textarea = () => document.querySelector('textarea') as HTMLTextAreaElement

async function flush(): Promise<void> {
  await act(async () => {
    await Promise.resolve()
    await Promise.resolve()
  })
}

beforeEach(() => {
  captured.onState = null
  conn.state = 'connected'
  conn.cbs.clear()
  agentStoreState.agents = [preparingAgent]
  agentStoreState.agentsLoaded = true
  agentStoreState.profiles = [{ id: AGENT, cwd: 'C:/x', display_name: null, last_failure: null, last_failure_reason: null }]
  useRuntimeStore.setState({ snapshot: null, socketEpoch: 0, revision: null, answered: false })
  client.runtimeStatus.mockReset()
  client.runtimeStatus.mockImplementation(() => new Promise(() => {}))
  client.spawnProfile.mockClear()
})
afterEach(() => {
  cleanup()
  vi.useRealTimers()
})

describe('RichSlot — a preparing agent shows its runtime progress', () => {
  // The subscription stub never announces a phase, so only the Preparing status itself can turn the input off here (the real 'detached' comes after a connection wait).
  it('the input is off from the first frame, before the subscription announces any phase', async () => {
    render(<RichSlot viewId="v1" agentId={AGENT} />)
    expect(textarea().disabled).toBe(true)
    await flush()
    expect(captured.onState).not.toBeNull()
    expect(textarea().disabled).toBe(true)
    expect(panel()?.dataset.runtimePreparing).toBe('claude/claude-agent-acp')
  })

  it('the progress panel takes the veil\'s place while the subscription stays detached', async () => {
    render(<RichSlot viewId="v1" agentId={AGENT} />)
    await flush()
    act(() => captured.onState?.('detached'))

    expect(panel()?.dataset.runtimePreparing).toBe('claude/claude-agent-acp')
    expect(panel()?.dataset.runtimeState).toBe('unknown')
    expect(panel()?.textContent).toContain('Checking…')
    expect(veil()).toBeNull()
  })

  it('a runtime-changed push updates the state word and the downloaded bytes', async () => {
    render(<RichSlot viewId="v1" agentId={AGENT} />)
    await flush()
    act(() => {
      useRuntimeStore.getState().merge({ socketEpoch: 1, snapshot: snapshot(1, entry('Downloading', { bytes: 12_500_000, total: 40_000_000 })) })
    })
    expect(panel()?.dataset.runtimeState).toBe('Downloading')
    expect(panel()?.textContent).toContain('Downloading · 12.5 of 40.0 MB')

    act(() => {
      useRuntimeStore.getState().merge({ socketEpoch: 1, snapshot: snapshot(2, entry('Installing')) })
    })
    expect(panel()?.dataset.runtimeState).toBe('Installing')
    expect(panel()?.textContent).not.toContain('MB')
  })

  it('asks runtime.status on mount and every 5 s while the entry is not terminal, and stops once it is', async () => {
    vi.useFakeTimers()
    client.runtimeStatus.mockResolvedValue({ socketEpoch: 1, snapshot: snapshot(1, entry('Queued')) })
    render(<RichSlot viewId="v1" agentId={AGENT} />)
    await act(async () => {
      await Promise.resolve()
    })
    expect(client.runtimeStatus).toHaveBeenCalledTimes(1)
    expect(panel()?.dataset.runtimeState).toBe('Queued')

    await act(async () => {
      await vi.advanceTimersByTimeAsync(5_000)
    })
    expect(client.runtimeStatus).toHaveBeenCalledTimes(2)

    client.runtimeStatus.mockResolvedValue({ socketEpoch: 1, snapshot: snapshot(2, entry('Ready', { path: 'C:/a' })) })
    await act(async () => {
      await vi.advanceTimersByTimeAsync(5_000)
    })
    expect(client.runtimeStatus).toHaveBeenCalledTimes(3)
    expect(panel()?.dataset.runtimeState).toBe('Ready')

    await act(async () => {
      await vi.advanceTimersByTimeAsync(15_000)
    })
    expect(client.runtimeStatus).toHaveBeenCalledTimes(3)
  })

  // A retry or reconnect: the held entry is an older connection's terminal state, the push of the new attempt was missed and the first ask fails —
  //   the panel must keep asking until an answer of this mount arrives.
  it('a cached terminal state does not stop the polling until an answer of this mount arrives, and a failed ask is retried', async () => {
    vi.useFakeTimers()
    useRuntimeStore.setState({ snapshot: snapshot(7, entry('Failed', { reason: 'old failure' })), socketEpoch: 1, revision: 7, answered: true })
    const warn = vi.spyOn(console, 'warn').mockImplementation(() => {})
    client.runtimeStatus.mockRejectedValueOnce(new Error('connection lost'))
    render(<RichSlot viewId="v1" agentId={AGENT} />)
    await act(async () => {
      await Promise.resolve()
    })
    expect(client.runtimeStatus).toHaveBeenCalledTimes(1)
    expect(panel()?.dataset.runtimeState).toBe('Failed')

    client.runtimeStatus.mockResolvedValue({ socketEpoch: 2, snapshot: snapshot(0, entry('Downloading', { bytes: 1_000_000, total: null })) })
    await act(async () => {
      await vi.advanceTimersByTimeAsync(5_000)
    })
    expect(client.runtimeStatus).toHaveBeenCalledTimes(2)
    expect(panel()?.dataset.runtimeState).toBe('Downloading')
    warn.mockRestore()
  })

  it('a lost connection shows the veil instead (the progress is live data)', async () => {
    render(<RichSlot viewId="v1" agentId={AGENT} />)
    await flush()
    act(() => {
      conn.state = 'reconnecting'
      for (const cb of conn.cbs) cb('reconnecting')
    })
    expect(panel()).toBeNull()
    expect(veil()).not.toBeNull()
  })

  it('once the agent is listed running the panel goes away', async () => {
    const { rerender } = render(<RichSlot viewId="v1" agentId={AGENT} />)
    await flush()
    agentStoreState.agents = [{ ...preparingAgent, status: { type: 'Running' } }]
    rerender(<RichSlot viewId="v1" agentId={AGENT} />)
    expect(panel()).toBeNull()
  })
})

describe('RichSlot — a preparing launch that failed shows the reason (kept view)', () => {
  it('the agent left the roster with RuntimeFailed recorded → the failure panel with the reason and a start action, not the veil', async () => {
    agentStoreState.agents = []
    agentStoreState.profiles = [
      { id: AGENT, cwd: 'C:/x', display_name: null, last_failure: 'RuntimeFailed', last_failure_reason: 'checksum mismatch\nfor adapter' },
    ]
    render(<RichSlot viewId="v1" agentId={AGENT} />)
    await flush()

    const failed = document.querySelector<HTMLElement>('[data-runtime-failed]')
    expect(failed).not.toBeNull()
    expect(failed!.querySelector('[data-runtime-failure-reason]')?.textContent).toBe('checksum mismatch\nfor adapter')
    expect(veil()).toBeNull()

    fireEvent.click(failed!.querySelector<HTMLElement>('[data-runtime-start]')!)
    expect(client.spawnProfile).toHaveBeenCalledWith(AGENT, false)
    await flush()
    expect(refreshProfiles).toHaveBeenCalled()
  })

  it('a refused start says so in the panel', async () => {
    agentStoreState.agents = []
    agentStoreState.profiles = [{ id: AGENT, cwd: 'C:/x', display_name: null, last_failure: 'RuntimeFailed', last_failure_reason: null }]
    client.spawnProfile.mockRejectedValueOnce(new Error('busy'))
    const warn = vi.spyOn(console, 'warn').mockImplementation(() => {})
    render(<RichSlot viewId="v1" agentId={AGENT} />)
    await flush()
    fireEvent.click(document.querySelector<HTMLElement>('[data-runtime-start]')!)
    await flush()
    expect(document.querySelector('[data-runtime-failed]')?.textContent).toContain('Start failed: Error: busy')
    warn.mockRestore()
  })
})

// ADR-0475: a kept chat view that turns Preparing hides its queued-input rows — they belong to an earlier incarnation and there is no session to cancel them against.
describe('RichSlot — the queued list while preparing', () => {
  it('rows queued while running are hidden once the agent is listed preparing', async () => {
    vi.useFakeTimers()
    agentStoreState.agents = [{ ...preparingAgent, status: { type: 'Running' } }]
    const { rerender } = render(<RichSlot viewId="v1" agentId={AGENT} />)
    await flush()
    act(() => captured.onState?.('live'))
    const op = { kind: 'Queued', id: 'X', text: 'hello' }
    act(() =>
      captured.onChunk!({ seq: 0, tag: FRAME_TAG_STRUCTURED_EVENT, bytes: new TextEncoder().encode(JSON.stringify({ type: 'QueuedInput', op })) }),
    )
    act(() => void vi.advanceTimersByTime(QUIET_MS))
    expect(document.querySelector('[data-queued-input="X"]')).not.toBeNull()

    agentStoreState.agents = [preparingAgent]
    rerender(<RichSlot viewId="v1" agentId={AGENT} />)
    expect(document.querySelector('[data-queued-inputs="1"]')).toBeNull()
    expect(panel()).not.toBeNull()
  })
})
