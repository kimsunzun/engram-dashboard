// eventBus — the peer state (ADR-0468): every window hooks up the broadcast first and then takes the shell's copy of the last one
// (never `peer.list`, which would make this PC's ID — ADR-0389 d3); the copy is kept only if no broadcast came meanwhile, an empty copy
// changes nothing; off the daemon the waiting requests go, so main's approval popup cannot lock main with every way out failing, and after a
// second nothing counts as connected (ADR-0600).

import { act, cleanup, render, screen } from '@testing-library/react'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'

import type { PeerAgents } from '../../crates/engram-dashboard-protocol/bindings/PeerAgents'
import type { PeerState } from '../../crates/engram-dashboard-protocol/bindings/PeerState'
import type { PeerStateRequest } from '../../crates/engram-dashboard-protocol/bindings/PeerStateRequest'

vi.mock('@tauri-apps/api/core', () => ({
  invoke: vi.fn(),
  Channel: class {
    onmessage: unknown = null
  },
}))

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

// The layout subscription and boot pull of eventBus are unrelated to this test (they call Tauri).
vi.mock('./viewStore', () => ({
  subscribeViewEvents: () => ({ dispose: () => {}, ready: Promise.resolve() }),
  initMainWindowFromBackend: async () => {},
}))
vi.mock('../commands/keybindings', async importOriginal => ({
  ...(await importOriginal<typeof import('../commands/keybindings')>()),
  pauseKeybindings: () => () => {},
}))

function peerState(word: string, requests: PeerStateRequest[] = []): PeerState {
  return { state: word, requests } as unknown as PeerState
}

const asked: PeerStateRequest = {
  request: 'r1',
  kind: 'add',
  summary: '',
  agent_id: 'a-1',
  agent_name: null,
  origin: null,
  asked_at_ms: 0,
  expires_in_s: 100,
  title: 'Engram — approval needed',
  heading: 'Allow it?',
  lines: [],
  popup: true,
  waits_for_ready: false,
}

function rowsOf(...names: string[]): PeerAgents {
  return { pcs: names.map(id => ({ id, agents: [], omitted: 0 })) }
}

function recordingClient(cached: () => Promise<PeerState | null>, cachedRows: () => Promise<PeerAgents | null> = async () => null) {
  const log: string[] = []
  const off = () => () => {}
  let peerCb: ((s: PeerState) => void) | null = null
  let rowsCb: ((a: PeerAgents) => void) | null = null
  let stateCb: ((s: string) => void) | null = null
  const client = {
    connectionState: 'connected',
    onAgentListUpdated: off,
    onStatusChanged: off,
    onRestoreResult: off,
    onProfileListUpdated: off,
    onHarnessesChanged: off,
    onRuntimeChanged: off,
    onDaemonReplaced: off,
    onUsageLimitsUpdated: off,
    getUsageSnapshot: vi.fn(async () => ({ socketEpoch: 0, snapshots: [] })),
    onConnectionStateChange: (cb: (s: string) => void) => {
      stateCb = cb
      cb(client.connectionState)
      return () => {}
    },
    onPeerStateUpdated: (cb: (s: PeerState) => void) => {
      log.push('listen')
      peerCb = cb
      return () => {}
    },
    getCachedPeerState: vi.fn(async () => {
      log.push('cached')
      return cached()
    }),
    onPeerAgentsUpdated: (cb: (a: PeerAgents) => void) => {
      log.push('listen rows')
      rowsCb = cb
      return () => {}
    },
    getCachedPeerAgents: vi.fn(async () => {
      log.push('cached rows')
      return cachedRows()
    }),
    peerCommand: vi.fn(async (name: string) => {
      log.push(name)
      return {}
    }),
  }
  return {
    client,
    log,
    broadcast: (s: PeerState) => peerCb?.(s),
    broadcastRows: (a: PeerAgents) => rowsCb?.(a),
    connection: (s: string) => stateCb?.(s),
  }
}

async function freshModules() {
  vi.resetModules()
  const bus = await import('./eventBus')
  const peers = await import('./peerStore')
  return { initEventBus: bus.initEventBus, usePeerStore: peers.usePeerStore }
}

async function flush(ticks = 8): Promise<void> {
  for (let i = 0; i < ticks; i++) await Promise.resolve()
}

afterEach(() => {
  cleanup()
  vi.restoreAllMocks()
})

describe('eventBus — the peer state at boot', () => {
  let usePeerStore: Awaited<ReturnType<typeof freshModules>>['usePeerStore']
  let initEventBus: Awaited<ReturnType<typeof freshModules>>['initEventBus']
  beforeEach(async () => {
    ;({ initEventBus, usePeerStore } = await freshModules())
  })

  it('hooks up the broadcast, then takes the shell\'s copy — never peer.list', async () => {
    const copy = peerState('ready')
    const rec = recordingClient(async () => copy)
    holder.client = rec.client
    await initEventBus()
    await flush()
    expect(rec.log).toEqual(['listen', 'cached', 'listen rows', 'cached rows'])
    expect(rec.client.peerCommand).not.toHaveBeenCalled()
    expect(usePeerStore.getState().state).toBe(copy)
  })

  it('an empty copy changes nothing', async () => {
    const held = peerState('held')
    usePeerStore.setState({ state: held })
    const rec = recordingClient(async () => null)
    holder.client = rec.client
    await initEventBus()
    await flush()
    expect(rec.log).toEqual(['listen', 'cached', 'listen rows', 'cached rows'])
    expect(usePeerStore.getState().state).toBe(held)
  })

  it('a broadcast that comes while the copy is read wins over the copy', async () => {
    let answer!: (s: PeerState | null) => void
    const rec = recordingClient(() => new Promise(resolve => (answer = resolve)))
    holder.client = rec.client
    await initEventBus()
    await flush()
    const pushed = peerState('pushed')
    rec.broadcast(pushed)
    answer(peerState('older copy'))
    await flush()
    expect(usePeerStore.getState().state).toBe(pushed)
  })
})

// ADR-0550: the other PCs' agent rows, a value of their own beside the state.
describe("eventBus — the other PCs' agent rows", () => {
  it("hooks up the push, then takes the shell's copy; each push replaces the whole list; off the daemon it stays", async () => {
    const { initEventBus, usePeerStore } = await freshModules()
    const rec = recordingClient(async () => null, async () => rowsOf('office', 'home'))
    holder.client = rec.client
    await initEventBus()
    await flush()
    expect(rec.log).toEqual(['listen', 'cached', 'listen rows', 'cached rows'])
    const names = () => [...usePeerStore.getState().agentsByPc.keys()]
    expect(names()).toEqual(['office', 'home'])

    // Each push stands for all of them.
    rec.broadcastRows(rowsOf('home'))
    expect(names()).toEqual(['home'])
    rec.connection('reconnecting')
    expect(names()).toEqual(['home'])
    rec.broadcastRows(rowsOf())
    expect(names()).toEqual([])
  })

  it('a push that comes while the copy is read wins over the copy', async () => {
    const { initEventBus, usePeerStore } = await freshModules()
    let answer!: (a: PeerAgents | null) => void
    const rec = recordingClient(async () => null, () => new Promise(resolve => (answer = resolve)))
    holder.client = rec.client
    await initEventBus()
    await flush()
    rec.broadcastRows(rowsOf('pushed'))
    answer(rowsOf('older'))
    await flush()
    expect([...usePeerStore.getState().agentsByPc.keys()]).toEqual(['pushed'])
  })
})

// ADR-0550: the PCs the agent tree groups by come from the state alone.
describe('peerStore — the listed PCs', () => {
  const state = (word: string, ...pcs: [string, string][]) =>
    ({ state: word, requests: [], pcs: pcs.map(([name, online]) => ({ id: name, name, online })) }) as unknown as PeerState

  it('a daemon still loading its peer link keeps the PCs, none connected; its first real list replaces them, an empty one too', async () => {
    const { usePeerStore } = await freshModules()
    const listed = () => usePeerStore.getState().listedPcs.map(({ name, online }) => [name, online])
    const { receive } = usePeerStore.getState()
    receive(state('ready', ['office', 'online'], ['home', 'offline']))
    receive(state('not_started'))
    expect(listed()).toEqual([['office', 'offline'], ['home', 'offline']])
    receive(state('ready', ['home', 'online']))
    expect(listed()).toEqual([['home', 'online']])
    receive(state('ready'))
    expect(listed()).toEqual([])
  })

  it("the shell's copy and the page's own read name the PCs too", async () => {
    const { usePeerStore } = await freshModules()
    holder.client = {
      getCachedPeerState: async () => state('ready', ['office', 'online']),
      peerCommand: async () => state('ready', ['home', 'online']),
    }
    const names = () => usePeerStore.getState().listedPcs.map(pc => pc.name)
    await usePeerStore.getState().fetchCached()
    expect(names()).toEqual(['office'])
    await usePeerStore.getState().read()
    expect(names()).toEqual(['home'])
  })

  it('a copy of the agent rows in flight when the connection dropped is not kept', async () => {
    const { usePeerStore } = await freshModules()
    let answer!: (a: PeerAgents | null) => void
    holder.client = { getCachedPeerAgents: () => new Promise(resolve => (answer = resolve)) }
    const fetching = usePeerStore.getState().fetchCachedAgents()
    usePeerStore.getState().dropRequests()
    answer(rowsOf('old'))
    await fetching
    expect(usePeerStore.getState().agentsByPc.size).toBe(0)
  })
})

describe('eventBus — a page that takes a live link for a dead one', () => {
  // Its state query failed at boot; the attach then finds the link, which was up all along, so the daemon pushes nothing.
  it("holds the shell's copies once it is connected, though the reads of its start were dropped", async () => {
    const { initEventBus, usePeerStore } = await freshModules()
    const rec = recordingClient(async () => peerState('ready', [asked]), async () => rowsOf('office'))
    rec.client.connectionState = 'down'
    holder.client = rec.client
    await initEventBus()
    await flush()
    expect(rec.client.getCachedPeerState).toHaveBeenCalledTimes(1)
    expect(usePeerStore.getState().state).toBeNull()
    expect(usePeerStore.getState().agentsByPc.size).toBe(0)

    rec.connection('connected')
    await flush()
    expect(usePeerStore.getState().state?.requests).toEqual([asked])
    expect([...usePeerStore.getState().agentsByPc.keys()]).toEqual(['office'])
  })
})

describe('eventBus — off the daemon', () => {
  it('the waiting requests go: the approval popup unmounts and main is not inert any more', async () => {
    const { initEventBus, usePeerStore } = await freshModules()
    const { default: ApprovalPopup } = await import('../slots/settings/pcLink/ApprovalPopup')
    const rec = recordingClient(async () => null)
    holder.client = rec.client
    await initEventBus()
    await flush()
    const main = render(<p>main</p>).container
    render(<ApprovalPopup />)
    act(() => rec.broadcast(peerState('ready', [asked])))
    expect(screen.getByTestId('approval-popup-overlay')).toBeTruthy()
    expect(main.hasAttribute('inert')).toBe(true)

    act(() => rec.connection('reconnecting'))
    expect(screen.queryByTestId('approval-popup-overlay')).toBeNull()
    expect(main.hasAttribute('inert')).toBe(false)
    expect(usePeerStore.getState().state?.state).toBe('ready')

    // Back on the daemon, its push brings the question again.
    act(() => rec.connection('connected'))
    act(() => rec.broadcast(peerState('ready', [asked])))
    expect(screen.getByTestId('approval-popup-overlay')).toBeTruthy()
  })
})

// ADR-0600 decisions 1, 2.
describe('eventBus — a daemon that is not reached', () => {
  const linked = {
    state: 'ready',
    requests: [],
    knocks: [{ id: 'k', name: null, count: 1, last_at_ms: 1 }],
    pcs: [{ id: 'office', name: 'office', online: 'online', warning: 'two copies', last_connected_ms: 5, route: 'direct', address_in_use: '10.0.0.5:1' }],
    phones: [{ id: 'p', name: 'pixel', connected: true, last_connected_ms: 5 }],
  } as unknown as PeerState
  const none = {
    ...linked,
    pcs: [{ id: 'office', name: 'office', online: 'offline', warning: null, last_connected_ms: null, route: null, address_in_use: null }],
    phones: [{ id: 'p', name: 'pixel', connected: false, last_connected_ms: null }],
  }

  async function connected() {
    const { initEventBus, usePeerStore } = await freshModules()
    const rec = recordingClient(async () => null)
    holder.client = rec.client
    await initEventBus()
    await flush()
    rec.broadcast(linked)
    return { rec, store: usePeerStore.getState }
  }
  beforeEach(() => {
    vi.useFakeTimers()
  })
  afterEach(() => {
    vi.useRealTimers()
  })

  it('after a second no PC and no phone counts as connected, for the page and for the agent tree, and the rest stays', async () => {
    const { rec, store } = await connected()
    rec.connection('reconnecting')
    vi.advanceTimersByTime(999)
    expect(store()).toMatchObject({ unreached: false, state: linked, listedPcs: linked.pcs })
    // Another state of a connection that is down does not start it over.
    rec.connection('down')
    vi.advanceTimersByTime(1)
    expect(store().unreached).toBe(true)
    expect(store().state).toStrictEqual(none)
    expect(store().listedPcs).toStrictEqual(none.pcs)
  })

  it('it ends at once with the connection; what the PCs are then comes with the next state of the daemon', async () => {
    const { rec, store } = await connected()
    rec.connection('down')
    vi.advanceTimersByTime(1000)
    rec.connection('connected')
    expect(store().unreached).toBe(false)
    expect(store().state).toStrictEqual(none)
    rec.broadcast(linked)
    expect(store()).toMatchObject({ state: linked, listedPcs: linked.pcs })
  })

  it('a drop shorter than a second changes nothing, however many follow each other', async () => {
    const { rec, store } = await connected()
    for (let i = 0; i < 3; i++) {
      rec.connection('reconnecting')
      vi.advanceTimersByTime(999)
      rec.connection('connected')
    }
    vi.advanceTimersByTime(5000)
    expect(store()).toMatchObject({ unreached: false, state: linked })
  })

  it('a state that is taken meanwhile claims no link either', async () => {
    const { rec, store } = await connected()
    rec.connection('down')
    vi.advanceTimersByTime(1000)
    store().receive(linked)
    expect(store().state).toStrictEqual(none)
  })
})

describe('peerStore — a drop wins over a read in flight', () => {
  it('a peer.list answer or a shell copy that was in flight when the requests were dropped does not bring them back', async () => {
    const { usePeerStore } = await freshModules()
    let listAnswer!: (s: PeerState) => void
    let copyAnswer!: (s: PeerState | null) => void
    holder.client = {
      peerCommand: () => new Promise(resolve => (listAnswer = resolve)),
      getCachedPeerState: () => new Promise(resolve => (copyAnswer = resolve)),
    }
    const reading = usePeerStore.getState().read()
    const fetching = usePeerStore.getState().fetchCached()
    usePeerStore.getState().dropRequests()
    listAnswer(peerState('from the list', [asked]))
    copyAnswer(peerState('from the copy', [asked]))
    await reading
    await fetching
    expect(usePeerStore.getState().state).toBeNull()

    // A read started after the drop is kept.
    const again = usePeerStore.getState().read()
    listAnswer(peerState('later', [asked]))
    await again
    expect(usePeerStore.getState().state?.requests).toHaveLength(1)
  })
})
