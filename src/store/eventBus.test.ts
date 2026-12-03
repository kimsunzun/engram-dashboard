// eventBus → harnessStore: a `HarnessesChanged` notice and a link that comes back both reach `useHarnessStore.changed()` (ADR-0441).
// initEventBus holds a promise that runs only once module-wide, so each test reads the modules anew.

import { afterEach, describe, expect, it, vi } from 'vitest'

import type { ConnectionState } from '../api/agentClient'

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
  const heard = { harnesses: null as ((revision: number) => void) | null, state: null as ((s: ConnectionState) => void) | null }
  const off = () => () => {}
  holder.client = {
    connectionState: 'connected' as ConnectionState,
    onAgentListUpdated: off,
    onStatusChanged: off,
    onRestoreResult: off,
    onProfileListUpdated: off,
    onUsageLimitsUpdated: off,
    onHarnessesChanged: (cb: (revision: number) => void) => {
      heard.harnesses = cb
      return () => {}
    },
    onConnectionStateChange: (cb: (s: ConnectionState) => void) => {
      heard.state = cb
      return () => {}
    },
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
