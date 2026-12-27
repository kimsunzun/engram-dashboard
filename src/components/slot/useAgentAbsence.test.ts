// The absence decision the three agent slots share (`useAgentAbsence`), one case per state, on a stub connection and a stub agent list.
//   That each slot draws its cover on it is `slotUnavailableVeil.test.tsx`.
import { act, cleanup, renderHook } from '@testing-library/react'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'

import type { ConnectionState, ViewPhase } from '../../api/agentClient'
import type { AgentStatus } from '../../api/types'

const conn = vi.hoisted(() => ({
  state: 'connected' as string,
  cbs: new Set<(s: string) => void>(),
  registered: 0,
}))
vi.mock('../../api/clientFactory', () => ({
  agentClient: {
    get connectionState() {
      return conn.state
    },
    onConnectionStateChange: (cb: (s: string) => void) => {
      conn.registered += 1
      conn.cbs.add(cb)
      cb(conn.state) // Same as the real one: one notification of the current state right at registration.
      return () => conn.cbs.delete(cb)
    },
  },
}))

const store = vi.hoisted(() => ({ agents: [] as unknown[], agentsLoaded: true }))
vi.mock('../../store/agentStore', () => ({
  useAgentStore: (selector: (s: typeof store) => unknown) => selector(store),
}))

import { useAgentAbsence, type AgentAbsence } from './useAgentAbsence'

const ID = 'aaaa-bbbb'

function setConnection(state: ConnectionState): void {
  act(() => {
    conn.state = state
    for (const cb of conn.cbs) cb(state)
  })
}

/** Renders the hook and keeps every frame it returned, the first one included. */
function mount(phase: ViewPhase | null = 'live', agentId: string | null = ID) {
  const frames: Array<Omit<AgentAbsence, 'agent'>> = []
  const view = renderHook(
    (p: { phase: ViewPhase | null }) => {
      const { agent: _agent, ...flags } = useAgentAbsence(agentId, p.phase)
      frames.push(flags)
      return flags
    },
    { initialProps: { phase } },
  )
  return { ...view, frames }
}

function list(status: AgentStatus): void {
  store.agents = [{ id: 'other', status: { type: 'Exited', code: 0 } }, { id: ID, status }]
}

const USABLE = { gone: false, connected: true, subscriptionDown: false, preparing: false, unavailable: false }

beforeEach(() => {
  conn.state = 'connected'
  conn.cbs.clear()
  conn.registered = 0
  store.agentsLoaded = true
  list({ type: 'Running' })
})
afterEach(cleanup)

describe('useAgentAbsence', () => {
  it('a running agent on a live subscription can be used, in one render and with one connection listener', () => {
    const { result, frames, unmount } = mount()
    expect(result.current).toEqual(USABLE)
    expect(frames).toHaveLength(1)
    expect(conn.registered).toBe(1)
    unmount()
    expect(conn.cbs.size).toBe(0)
  })

  it.each<AgentStatus>([{ type: 'Exited', code: 0 }, { type: 'Killed' }, { type: 'Failed', message: 'x' }])('$type is gone', status => {
    list(status)
    expect(mount().frames).toEqual([{ ...USABLE, gone: true, unavailable: true }])
  })

  it('an exiting agent can still be used', () => {
    list({ type: 'Exiting' })
    expect(mount().result.current).toEqual(USABLE)
  })

  it('an agent missing from the received list is gone; before the list is received it is not', () => {
    store.agents = []
    expect(mount().result.current).toEqual({ ...USABLE, gone: true, unavailable: true })
    store.agentsLoaded = false
    expect(mount().result.current).toEqual(USABLE)
  })

  it('no agent id is not gone', () => {
    expect(mount(null, null).result.current).toEqual(USABLE)
  })

  it.each<ConnectionState>(['reconnecting', 'down'])('%s is unavailable from the first frame and not gone; the connection coming back lifts it', state => {
    conn.state = state
    const { result, frames } = mount()
    expect(frames).toEqual([{ ...USABLE, connected: false, unavailable: true }])
    setConnection('connected')
    expect(result.current).toEqual(USABLE)
  })

  it('a connection lost after mount is unavailable', () => {
    const { result } = mount()
    setConnection('reconnecting')
    expect(result.current).toEqual({ ...USABLE, connected: false, unavailable: true })
  })

  it.each<[ViewPhase | null, boolean]>([
    [null, false],
    ['buffering', false],
    ['live', false],
    ['detached', true],
    ['error', true],
  ])('subscription phase %s — down: %s', (phase, down) => {
    expect(mount(phase).result.current).toEqual({ ...USABLE, subscriptionDown: down, unavailable: down })
  })

  it('a phase change is read in the same render', () => {
    const { result, rerender, frames } = mount()
    rerender({ phase: 'detached' })
    expect(result.current.unavailable).toBe(true)
    expect(frames).toHaveLength(2)
  })

  it('a preparing agent is unavailable from the first frame, before any phase, and not gone', () => {
    list({ type: 'Preparing', runtime: { name: 'r', version: '1' } as never })
    expect(mount(null).frames).toEqual([{ ...USABLE, preparing: true, unavailable: true }])
  })
})
