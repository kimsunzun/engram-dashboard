// Value mirror of the daemon's peer state: this PC's ID and addresses, the trusted PCs with their link state, refused PCs, waiting
//   requests and the network settings. ★All behaviour is the daemon's★ — this store only holds what came.
// Two ways in, one shape: the broadcast (`AgentEvent::PeerStateUpdated`, relayed while the shell's UI is built — eventBus hooks it)
//   and a `peer.list` read — the PC connection tab's on mount (which also makes this PC's ID the first time — ADR-0389 d3). At boot each
//   window takes the shell's copy of the last broadcast instead (`fetchCached`, no daemon call). While the daemon connection is not up
//   the waiting requests are dropped (`dropRequests`). A read answer that comes back
//   after a broadcast arrived is dropped: the broadcast is newer (copies of one connection come in order). The read leaves the agent
//   rows out (`--agents false`), as the broadcast does: every PC's rows could grow one answer past the shell's message cap.
// The agent tree's two values (ADR-0550): `listedPcs` = the PCs of the state, which alone says who is listed, under what name and in what
//   state; `agentsByPc` = their agent rows, a message of its own whose every push is a whole snapshot. The rows can be behind the state, so
//   they only fill the PCs the state lists. Both stay while the connection is not up; the next one starts from pushes of its own.
// ★What only the daemon can know is no claim of this store without it★ (ADR-0600 decisions 1, 2): once the daemon has not been reached for
//   [`SHOW_AFTER_MS`] (`unreached`) every PC of the state and of `listedPcs` is offline and every phone not connected, without a last time, route or
//   warning, and nothing is said of an endpoint that failed. ★This is the one place of that rule★: the PC connection page, a phone's list of the other PCs and the agent tree read the store and ask no
//   connection. It ends with the connection; what the PCs are then comes with the daemon's next state.
// ★A daemon still loading its peer link does not know its list yet★ (`not_started`, no PC): `listedPcs` keeps the ones it had, none of them
//   connected.
// The store calls only `agentClient` (ADR-0011).
// ADR-0394

import { create } from 'zustand'

import type { PeerAgents } from '../../crates/engram-dashboard-protocol/bindings/PeerAgents'
import type { PeerAgentsPc } from '../../crates/engram-dashboard-protocol/bindings/PeerAgentsPc'
import type { PeerState } from '../../crates/engram-dashboard-protocol/bindings/PeerState'
import type { PeerStatePc } from '../../crates/engram-dashboard-protocol/bindings/PeerStatePc'
import { agentClient } from '../api/clientFactory'
import { SHOW_AFTER_MS } from '../components/ui/daemonWait'

export type ListedPc = Pick<PeerStatePc, 'id' | 'name' | 'online'>

/** What [`PeerStoreState.read`] came to: `ok` = its own answer, also kept; `failed` = the call failed, or a broadcast, a drop or the answer of a later read came meanwhile. */
export type PeerRead = { ok: PeerState } | { failed: true }

interface PeerStoreState {
  /** The last state received — `null` until the first one. */
  state: PeerState | null
  /** Broadcasts received so far — a read started before the latest one does not overwrite it. */
  broadcasts: number
  /** The last read failed (connection down, daemon refused) — shown as a line; the held state stays. */
  readFailed: boolean
  /** Times the waiting requests were dropped — a read started before the latest drop does not bring them back. */
  drops: number
  /** The daemon connection is not up, from its end on: a question that is not listed has not been answered, it was dropped. */
  down: boolean
  /** The daemon has not been reached for [`SHOW_AFTER_MS`] (module head). */
  unreached: boolean
  /** The other PCs on the list, in its order; empty = none, or nothing has come yet. */
  listedPcs: readonly ListedPc[]
  /** The last agent rows by PC id. */
  agentsByPc: ReadonlyMap<string, PeerAgentsPc>
  receive(state: PeerState): void
  receiveAgents(agents: PeerAgents): void
  /** [`fetchCached`] for the agent rows — kept unless a push or a drop came meanwhile. Does not throw. */
  fetchCachedAgents(): Promise<void>
  /**
   * Reads `peer.list` (the human path) and keeps the answer unless a broadcast, a drop or the answer of a later read came meanwhile; a
   * failure is kept as `readFailed` unless a broadcast or that answer came — a newer state is not marked stale, but one left after a drop
   * is. Does not throw.
   */
  read(): Promise<PeerRead>
  /**
   * Reads the shell's copy of the last broadcast (ADR-0468 — no daemon call, so no ID is made) and keeps it unless a broadcast came
   * meanwhile or the requests were dropped; an empty copy changes nothing. Call it after the broadcast hookup. Does not throw.
   */
  fetchCached(): Promise<void>
  /**
   * The daemon connection is not up: the waiting requests go — no answer can reach the daemon now, so a question left on screen would
   * lock main with every way out failing. The daemon pushes them again when the shell subscribes on the next connection. A read in
   * flight then is not kept (`drops`).
   */
  dropRequests(): void
  /** Whether the daemon connection is up, on every change of it. */
  // ADR-0600
  connection(up: boolean): void
  /** The link stands for another daemon: its PCs, phones and requests go, and nothing still being read of it is kept. */
  // ADR-0554
  daemonReplaced(): void
}

function byId({ pcs }: PeerAgents): ReadonlyMap<string, PeerAgentsPc> {
  return new Map(pcs.map(pc => [pc.id, pc]))
}

/** `state` with no PC and no phone connected, and nothing said of a link or of why there can be none. */
// ADR-0600 decision 2
function unlinked(state: PeerState): PeerState {
  return {
    ...state,
    ...(state.endpoint === 'error' && { endpoint: 'off', endpoint_error: null, endpoint_reason: null }),
    pcs: state.pcs.map(pc => ({ ...pc, online: 'offline', warning: null, last_connected_ms: null, route: null, address_in_use: null })),
    ...(state.phones && { phones: state.phones.map(phone => ({ ...phone, connected: false, last_connected_ms: null })) }),
  }
}

/** The state and the list it names (module head). */
function withList(came: PeerState, { listedPcs, unreached }: Pick<PeerStoreState, 'listedPcs' | 'unreached'>): Pick<PeerStoreState, 'state' | 'listedPcs'> {
  const state = unreached ? unlinked(came) : came
  const unknown = state.state === 'not_started'
  return { state, listedPcs: unknown ? listedPcs.map(pc => ({ ...pc, online: 'offline' })) : state.pcs }
}

/** Runs from the connection's end until `unreached`. */
let unreachedTimer: ReturnType<typeof setTimeout> | undefined

/** Reads sent, and the latest whose outcome was taken: one sent before it is older, whenever its answer comes. */
let sent = 0
let taken = 0

export const usePeerStore = create<PeerStoreState>()((set, get) => ({
  state: null,
  broadcasts: 0,
  readFailed: false,
  drops: 0,
  down: false,
  unreached: false,
  listedPcs: [],
  agentsByPc: new Map(),

  receiveAgents: agents => set({ agentsByPc: byId(agents) }),

  fetchCachedAgents: async () => {
    const { agentsByPc: before, drops } = get()
    try {
      const cached = await agentClient.getCachedPeerAgents()
      if (cached !== null && get().agentsByPc === before && get().drops === drops) set({ agentsByPc: byId(cached) })
    } catch (e) {
      console.warn('[peerStore] getCachedPeerAgents failed:', e)
    }
  },

  receive: state => set(s => ({ ...withList(state, s), broadcasts: s.broadcasts + 1, readFailed: false })),

  read: async () => {
    const { broadcasts: before, drops } = get()
    const n = ++sent
    try {
      const answer = (await agentClient.peerCommand('peer.list', { agents: false })) as PeerState
      if (get().broadcasts !== before || get().drops !== drops || n < taken) return { failed: true }
      taken = n
      set(s => ({ ...withList(answer, s), readFailed: false }))
      return { ok: answer }
    } catch (e) {
      console.warn('[peerStore] peer.list failed:', e)
      // A drop meanwhile still marks it: the state left on screen is stale then too.
      if (get().broadcasts === before && n >= taken) set({ readFailed: true })
      return { failed: true }
    }
  },

  fetchCached: async () => {
    const { broadcasts: before, drops } = get()
    try {
      const cached = await agentClient.getCachedPeerState()
      if (cached !== null && get().broadcasts === before && get().drops === drops) {
        set(s => ({ ...withList(cached, s), readFailed: false }))
      }
    } catch (e) {
      console.warn('[peerStore] getCachedPeerState failed:', e)
    }
  },

  daemonReplaced: () => {
    taken = ++sent
    set(s => ({ state: null, readFailed: false, drops: s.drops + 1, listedPcs: [], agentsByPc: new Map() }))
  },

  connection: up => {
    set({ down: !up })
    if (up) {
      clearTimeout(unreachedTimer)
      unreachedTimer = undefined
      set({ unreached: false })
    } else if (unreachedTimer === undefined && !get().unreached) {
      unreachedTimer = setTimeout(() => {
        unreachedTimer = undefined
        set(({ state, listedPcs }) => ({ unreached: true, ...(state !== null && withList(state, { listedPcs, unreached: true })) }))
      }, SHOW_AFTER_MS)
    }
  },

  dropRequests: () => {
    const state = get().state
    set(s => ({
      drops: s.drops + 1,
      ...(state !== null && state.requests.length > 0 ? { state: { ...state, requests: [] } } : {}),
    }))
  },
}))
