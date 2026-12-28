import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'

import type { ConnectionState } from '../api/agentClient'
import { useAgentStore } from '../store/agentStore'
import { libraryTriggers, type TriggerClient } from './libraryTriggers'
import { startGraphSource } from './reference-graph/graphSource'

type Cb = (...args: never[]) => void

function fakeClient(state: ConnectionState = 'connected') {
  const subs = {
    library: new Set<Cb>(),
    agents: new Set<Cb>(),
    profiles: new Set<Cb>(),
    connection: new Set<(s: ConnectionState) => void>(),
  }
  const add = <T extends Cb>(set: Set<T>, cb: T) => {
    set.add(cb)
    return () => set.delete(cb)
  }
  let current = state
  const client: TriggerClient = {
    get connectionState() {
      return current
    },
    onLibraryChanged: cb => add(subs.library, cb as Cb),
    onAgentListUpdated: cb => add(subs.agents, cb as Cb),
    onProfileListUpdated: cb => add(subs.profiles, cb as Cb),
    onConnectionStateChange: cb => {
      subs.connection.add(cb)
      cb(client.connectionState)
      return () => subs.connection.delete(cb)
    },
  }
  const emit = (set: Set<Cb>, list: unknown[] = []) => {
    for (const cb of set) (cb as (list: unknown[]) => void)(list)
  }
  const setState = (s: ConnectionState) => {
    current = s
    for (const cb of subs.connection) cb(s)
  }
  return { client, subs, emit, setState }
}

let ioCallbacks: IntersectionObserverCallback[] = []
class FakeIO {
  constructor(cb: IntersectionObserverCallback) {
    ioCallbacks.push(cb)
  }
  observe() {}
  disconnect() {}
}
const seen = (isIntersecting: boolean) => {
  for (const cb of ioCallbacks) cb([{ isIntersecting } as IntersectionObserverEntry], {} as IntersectionObserver)
}

const flush = () => new Promise(r => setTimeout(r, 0))

describe('libraryTriggers — every trigger re-fetches', () => {
  beforeEach(() => {
    ioCallbacks = []
    vi.stubGlobal('IntersectionObserver', FakeIO)
  })
  afterEach(() => vi.unstubAllGlobals())

  async function setup(state: ConnectionState = 'connected') {
    const f = fakeClient(state)
    const fetch = vi.fn(async () => ({ nodes: [], edges: [] }))
    const stop = startGraphSource({
      fetch,
      triggers: libraryTriggers(f.client, document.createElement('div')),
      onReply: () => {},
      onError: () => {},
    })
    await flush()
    expect(fetch).toHaveBeenCalledTimes(1)
    return { ...f, fetch, stop }
  }

  it('library-changed', async () => {
    const s = await setup()
    s.emit(s.subs.library)
    await flush()
    expect(s.fetch).toHaveBeenCalledTimes(2)
  })

  it('agent-list-updated', async () => {
    const s = await setup()
    s.emit(s.subs.agents)
    await flush()
    expect(s.fetch).toHaveBeenCalledTimes(2)
  })

  // ADR-0555: a phone gets such a list after every resize of a terminal on the PC.
  it('an agent list that differs in terminal sizes only re-fetches nothing, one that differs in anything else does', async () => {
    const agent = { id: 'a', name: 'one', cwd: 'C:/w', status: { type: 'Running' }, cols: 80, rows: 24, epoch: 1 }
    const s = await setup()
    s.emit(s.subs.agents, [agent])
    await flush()
    expect(s.fetch).toHaveBeenCalledTimes(2)
    s.emit(s.subs.agents, [{ ...agent, cols: 120, rows: 40 }])
    await flush()
    expect(s.fetch).toHaveBeenCalledTimes(2)
    s.emit(s.subs.agents, [{ ...agent, cols: 100, name: 'two' }])
    await flush()
    expect(s.fetch).toHaveBeenCalledTimes(3)
    // The same list once more is no news of sizes: it re-fetches as before.
    s.emit(s.subs.agents, [{ ...agent, cols: 100, name: 'two' }])
    await flush()
    expect(s.fetch).toHaveBeenCalledTimes(4)
  })

  it('a viewer opened later compares with the list the window has', async () => {
    const agent = { id: 'a', name: 'one', cwd: 'C:/w', status: { type: 'Running' }, cols: 80, rows: 24, epoch: 1 }
    useAgentStore.setState({ agents: [agent] as never, agentsLoaded: true })
    try {
      const s = await setup()
      s.emit(s.subs.agents, [{ ...agent, cols: 120 }])
      await flush()
      expect(s.fetch).toHaveBeenCalledTimes(1)
    } finally {
      useAgentStore.setState({ agents: [], agentsLoaded: false })
    }
  })

  it('profile-list-updated', async () => {
    const s = await setup()
    s.emit(s.subs.profiles)
    await flush()
    expect(s.fetch).toHaveBeenCalledTimes(2)
  })

  it('the link connected again — only on the change into connected', async () => {
    const s = await setup('connected')
    s.setState('connected')
    await flush()
    expect(s.fetch).toHaveBeenCalledTimes(1)
    s.setState('reconnecting')
    await flush()
    expect(s.fetch).toHaveBeenCalledTimes(1)
    s.setState('connected')
    await flush()
    expect(s.fetch).toHaveBeenCalledTimes(2)
  })

  it('the slot becoming visible — the first report only records the start', async () => {
    const s = await setup()
    seen(true)
    await flush()
    expect(s.fetch).toHaveBeenCalledTimes(1)
    seen(false)
    await flush()
    expect(s.fetch).toHaveBeenCalledTimes(1)
    seen(true)
    await flush()
    expect(s.fetch).toHaveBeenCalledTimes(2)
  })

  it('the window gaining focus', async () => {
    const s = await setup()
    window.dispatchEvent(new Event('focus'))
    await flush()
    expect(s.fetch).toHaveBeenCalledTimes(2)
  })

  it('stop releases the client subscriptions and the focus listener', async () => {
    const s = await setup()
    s.stop()
    expect(s.subs.library.size + s.subs.agents.size + s.subs.profiles.size + s.subs.connection.size).toBe(0)
    window.dispatchEvent(new Event('focus'))
    await flush()
    expect(s.fetch).toHaveBeenCalledTimes(1)
  })
})
