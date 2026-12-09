// Value mirror of the daemon's peer state: this PC's ID and addresses, the trusted PCs with their link state, refused PCs, waiting
//   requests and the network settings. ★All behaviour is the daemon's★ — this store only holds what came.
// Two ways in, one shape: the broadcast (`AgentEvent::PeerStateUpdated`, relayed while the shell's UI is built — eventBus hooks it)
//   and a `peer.list` read — the PC connection tab's on mount (which also makes this PC's ID the first time — ADR-0389 d3). At boot each
//   window takes the shell's copy of the last broadcast instead (`fetchCached`, no daemon call). While the daemon connection is not up
//   the waiting requests are dropped (`dropRequests`). A read answer that comes back
//   after a broadcast arrived is dropped: the broadcast is newer (copies of one connection come in order). The read leaves the agent
//   rows out (`--agents false`), as the broadcast does: the app does not show them, and every PC's rows could grow one answer past
//   the shell's message cap.
// A `peer.acceptNew` answer also sets the accept-new window (`acceptNewAnswered`), under the same newer-broadcast rule.
// The store calls only `agentClient` (ADR-0011).
// ADR-0394

import { create } from 'zustand'

import type { PeerState } from '../../crates/engram-dashboard-protocol/bindings/PeerState'
import { agentClient } from '../api/clientFactory'

interface PeerStoreState {
  /** The last state received — `null` until the first one. */
  state: PeerState | null
  /** Broadcasts received so far — a read started before the latest one does not overwrite it. */
  broadcasts: number
  /** The last read failed (connection down, daemon refused) — shown as a line; the held state stays. */
  readFailed: boolean
  /** Times the waiting requests were dropped — a read started before the latest drop does not bring them back. */
  drops: number
  receive(state: PeerState): void
  /**
   * Reads `peer.list` (the human path) and keeps the answer unless a broadcast or a drop came meanwhile; a failure is kept as
   * `readFailed` unless a broadcast came meanwhile — a newer state is not marked stale, but one left after a drop is. Does not throw.
   */
  read(): Promise<void>
  /**
   * The accept-new window as a `peer.acceptNew` answer gives it, kept unless a broadcast or a drop came after `since` (taken before the
   * command was sent) — so [Stop allowing] follows a confirmed open even when the read after it fails and no push comes.
   */
  acceptNewAnswered(acceptNew: PeerState['accept_new'], since: { broadcasts: number; drops: number }): void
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
}

export const usePeerStore = create<PeerStoreState>()((set, get) => ({
  state: null,
  broadcasts: 0,
  readFailed: false,
  drops: 0,

  receive: state => set(s => ({ state, broadcasts: s.broadcasts + 1, readFailed: false })),

  read: async () => {
    const { broadcasts: before, drops } = get()
    try {
      const answer = (await agentClient.peerCommand('peer.list', { agents: false })) as PeerState
      if (get().broadcasts === before && get().drops === drops) set({ state: answer, readFailed: false })
    } catch (e) {
      console.warn('[peerStore] peer.list failed:', e)
      // A drop meanwhile still marks it: the state left on screen is stale then too.
      if (get().broadcasts === before) set({ readFailed: true })
    }
  },

  acceptNewAnswered: (acceptNew, since) => {
    const { state, broadcasts, drops } = get()
    if (state !== null && broadcasts === since.broadcasts && drops === since.drops) set({ state: { ...state, accept_new: acceptNew } })
  },

  fetchCached: async () => {
    const { broadcasts: before, drops } = get()
    try {
      const cached = await agentClient.getCachedPeerState()
      if (cached !== null && get().broadcasts === before && get().drops === drops) set({ state: cached, readFailed: false })
    } catch (e) {
      console.warn('[peerStore] getCachedPeerState failed:', e)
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
