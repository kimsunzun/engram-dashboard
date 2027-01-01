// eventBus → harnessStore: a `HarnessesChanged` notice and a link that comes back both reach `useHarnessStore.changed()` (ADR-0441).
// initEventBus holds a promise that runs only once module-wide, so each test reads the modules anew.

import { afterEach, describe, expect, it, vi } from 'vitest'

import type { ConnectionState, RuntimeReading } from '../api/agentClient'
import type { AgentStatus, RuntimeSnapshot, TerminalInfo } from '../api/types'

function snapshot(revision: number): RuntimeSnapshot {
  return { revision, node: { state: 'Ready', reason: null, url: null, path: null, bytes: null, total: null }, adapters: [] }
}

const holder = vi.hoisted(() => ({ client: null as unknown as Record<string, unknown> }))
vi.mock('../api/clientFactory', () => ({
  agentClient: new Proxy(
    {},
    {
      get(_t, prop: string) {
        const v = holder.client[prop]
        return typeof v === 'function' ? (v as (...a: unknown[]) => unknown).bind(holder.client) : v
      },
    },
  ),
}))

// The layout subscription and boot pull of eventBus call Tauri — not this test's concern.
vi.mock('./viewStore', () => ({
  subscribeViewEvents: () => ({ dispose: () => {}, ready: Promise.resolve() }),
  initMainWindowFromBackend: async () => {},
}))

function stubClient() {
  const heard = {
    harnesses: null as ((revision: number) => void) | null,
    state: null as ((s: ConnectionState) => void) | null,
    runtime: null as ((reading: RuntimeReading) => void) | null,
    status: null as ((id: string, status: AgentStatus, epoch: number) => void) | null,
    terminals: null as ((terminals: TerminalInfo[]) => void) | null,
  }
  const off = () => () => {}
  holder.client = {
    connectionState: 'connected' as ConnectionState,
    onAgentListUpdated: off,
    onStatusChanged: (cb: (id: string, status: AgentStatus, epoch: number) => void) => {
      heard.status = cb
      return () => {}
    },
    onRestoreResult: off,
    onProfileListUpdated: off,
    onPeerStateUpdated: off,
    getCachedPeerState: async () => null,
    onPeerAgentsUpdated: off,
    getCachedPeerAgents: async () => null,
    onUsageLimitsUpdated: off,
    onHarnessesChanged: (cb: (revision: number) => void) => {
      heard.harnesses = cb
      return () => {}
    },
    onDaemonReplaced: off,
    onTerminalListUpdated: (cb: (terminals: TerminalInfo[]) => void) => {
      heard.terminals = cb
      return () => {}
    },
    pullTerminals: vi.fn(async () => heard.terminals?.([{ id: 'copy' } as TerminalInfo])),
    requestTerminals: vi.fn(async () => undefined),
    onRuntimeChanged: (cb: (reading: RuntimeReading) => void) => {
      heard.runtime = cb
      return () => {}
    },
    onConnectionStateChange: (cb: (s: ConnectionState) => void) => {
      heard.state = cb
      return () => {}
    },
    runtimeStatus: vi.fn(async (): Promise<RuntimeReading> => ({ socketEpoch: 2, snapshot: snapshot(0) })),
    getUsageSnapshot: vi.fn(async () => ({ socketEpoch: 0, snapshots: [] })),
    getAgents: vi.fn(async () => []),
    listProfiles: vi.fn(async () => []),
  }
  return heard
}

async function freshBus() {
  vi.resetModules()
  const bus = await import('./eventBus')
  const harness = await import('./harnessStore')
  const changed = vi.fn()
  harness.useHarnessStore.setState({ changed })
  return { initEventBus: bus.initEventBus, changed }
}

afterEach(() => {
  delete (globalThis as Record<string, unknown>).__engramCmd
})

describe('eventBus → harnessStore', () => {
  it('a HarnessesChanged notice asks the harness store to re-ask', async () => {
    const heard = stubClient()
    const { initEventBus, changed } = await freshBus()
    await initEventBus()
    expect(changed).not.toHaveBeenCalled()
    heard.harnesses!(3)
    expect(changed).toHaveBeenCalledTimes(1)
  })

  it('the link coming back asks the harness store to re-ask (a notice may have been dropped meanwhile)', async () => {
    const heard = stubClient()
    const { initEventBus, changed } = await freshBus()
    await initEventBus()
    heard.state!('reconnecting')
    heard.state!('connected')
    await vi.waitFor(() => expect(changed).toHaveBeenCalledTimes(1))
  })
})

// ADR-0475: the push goes into the runtime store; a reconnect re-asks runtime.status while a panel watches, and the new connection's answer resets the floor.
describe('eventBus → runtimeStore', () => {
  async function freshRuntimeBus() {
    vi.resetModules()
    const bus = await import('./eventBus')
    const runtime = await import('./runtimeStore')
    return { initEventBus: bus.initEventBus, useRuntimeStore: runtime.useRuntimeStore }
  }

  it('a RuntimeChanged push lands in the runtime store', async () => {
    const heard = stubClient()
    const { initEventBus, useRuntimeStore } = await freshRuntimeBus()
    await initEventBus()
    heard.runtime!({ socketEpoch: 1, snapshot: snapshot(3) })
    expect(useRuntimeStore.getState().snapshot?.revision).toBe(3)
  })

  it('a reconnect while a panel watches re-asks runtime.status, and the new socket\'s smaller revision replaces the old one', async () => {
    const heard = stubClient()
    const { initEventBus, useRuntimeStore } = await freshRuntimeBus()
    await initEventBus()
    const runtimeStatus = holder.client.runtimeStatus as ReturnType<typeof vi.fn>
    runtimeStatus.mockResolvedValueOnce({ socketEpoch: 1, snapshot: snapshot(5) })
    const release = useRuntimeStore.getState().watch()
    await vi.waitFor(() => expect(useRuntimeStore.getState().snapshot?.revision).toBe(5))

    heard.state!('reconnecting')
    heard.state!('connected')
    await vi.waitFor(() => expect(runtimeStatus).toHaveBeenCalledTimes(2))
    await vi.waitFor(() => expect(useRuntimeStore.getState().socketEpoch).toBe(2))
    expect(useRuntimeStore.getState().snapshot?.revision).toBe(0)
    release()
  })

  it('a reconnect with no panel watching asks nothing', async () => {
    const heard = stubClient()
    const { initEventBus } = await freshRuntimeBus()
    await initEventBus()
    heard.state!('reconnecting')
    heard.state!('connected')
    await vi.waitFor(() => expect(holder.client.listProfiles).toHaveBeenCalled())
    expect(holder.client.runtimeStatus).not.toHaveBeenCalled()
  })
})

describe('eventBus → the lists on a connection', () => {
  async function busOn(state: ConnectionState) {
    const heard = stubClient()
    holder.client.connectionState = state
    holder.client.getAgents = vi.fn(async () => [{ id: 'a1' }])
    vi.resetModules()
    const bus = await import('./eventBus')
    const { useAgentStore } = await import('./agentStore')
    await bus.initEventBus()
    return { heard, useAgentStore }
  }

  // The bus starts before the attach answers, and the boot load of `App` may still wait or have failed.
  it('a first connection made after the bus started reads the agents and profiles', async () => {
    const { heard, useAgentStore } = await busOn('down')
    heard.state!('down')
    expect(holder.client.getAgents).not.toHaveBeenCalled()
    heard.state!('connected')
    await vi.waitFor(() => expect(holder.client.listProfiles).toHaveBeenCalledTimes(1))
    expect(useAgentStore.getState().agents.map(a => a.id)).toEqual(['a1'])
  })

  it('a link already up when the bus starts is left to the boot load', async () => {
    const { heard } = await busOn('connected')
    heard.state!('connected')
    expect(holder.client.getAgents).not.toHaveBeenCalled()
  })
})

// ADR-0475: the status notice's epoch is passed on to the store, which drops another incarnation's.
describe('eventBus → agentStore status epoch', () => {
  it('passes the epoch of a status notice on', async () => {
    const heard = stubClient()
    vi.resetModules()
    const bus = await import('./eventBus')
    const store = await import('./agentStore')
    await bus.initEventBus()
    store.useAgentStore.setState({ agents: [{ id: 'a1', epoch: 4, status: { type: 'Running' } } as never] })
    heard.status!('a1', { type: 'Killed' }, 3)
    expect(store.useAgentStore.getState().agents[0].status).toEqual({ type: 'Running' })
    heard.status!('a1', { type: 'Killed' }, 4)
    expect(store.useAgentStore.getState().agents[0].status).toEqual({ type: 'Killed' })
  })
})

// ADR-0603
describe('eventBus → terminalStore', () => {
  it("takes the shell's copy once it listens, every list after it, and asks the daemon on a connection that comes up", async () => {
    const heard = stubClient()
    vi.resetModules()
    const bus = await import('./eventBus')
    const { useTerminalStore } = await import('./terminalStore')
    expect(useTerminalStore.getState().loaded).toBe(false)
    await bus.initEventBus()
    expect(useTerminalStore.getState()).toMatchObject({ terminals: [{ id: 'copy' }], loaded: true })
    heard.terminals!([])
    expect(useTerminalStore.getState()).toMatchObject({ terminals: [], loaded: true })
    expect(holder.client.requestTerminals).not.toHaveBeenCalled()
    heard.state!('reconnecting')
    heard.state!('connected')
    await vi.waitFor(() => expect(holder.client.requestTerminals).toHaveBeenCalledTimes(1))
  })
})
