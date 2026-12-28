import { create } from 'zustand'

import type { AgentInfo, AgentProfile, AgentStatus } from '../api/types'

interface AgentState {
  /** The real agent list of the backend. agent-list-updated is the authoritative replacement basis (T-4). */
  agents: AgentInfo[]
  /**
   * Whether the authoritative roster has been received even once (ADR-0148). `agents: []` alone cannot tell "not received yet" (right after launch/reconnect) from "really empty" — the slot of an agent reaped by exit showed "Connecting to agent…". connectionState looks only at the transport layer, so it cannot stand in. setAgents sets it and only [`daemonReplaced`] takes it down — boot pull, reconnect resync and broadcast all pass that one place.
   */
  agentsLoaded: boolean
  /**
   * All saved agent profiles (running ones included). No profile change event (ADR-0018): loaded once at boot + replaced by a listProfiles refetch right after create/delete/activate. The tree synthesizes profiles ∖ agents into "Reserved" nodes (mergeTreeNodes).
   */
  profiles: AgentProfile[]
  /**
   * Whether the profile list has been received even once (ADR-0148 — counterpart of agentsLoaded). The profile pull can be late or fail (the boot pull can finally fail after retries — `App.tsx` `bootPull`; other re-reads are one-shots), and reading `profiles: []` as "no profiles" would **misclassify a living corpse slot as "no target" and unmount early a view preserving the conversation**. So "no profile" is decided only after this is set (else it stays at "connecting").
   */
  profilesLoaded: boolean
  selectedAgentId: string | null
  /**
   * Which daemon all this is of — goes up in [`daemonReplaced`]. A component that keeps what it read from the daemon by itself drops it when this
   * changes (as part of its `key`, or beside the value).
   */
  daemon: number
  /** The link stands for another daemon: nothing here is known any more, the "loaded" marks included. */
  // ADR-0554
  daemonReplaced: () => void
  setSelectedAgent: (id: string | null) => void
  /** Full replacement on agent-list-updated. Existence/removal is decided only by this. */
  setAgents: (agents: AgentInfo[]) => void
  /** Full replacement of the profiles with the listProfiles refetch result. */
  setProfiles: (profiles: AgentProfile[]) => void
  /**
   * On agent-status-changed, only that agent's status is updated (badge). T-4: Killed/Exited is not removed from the list; removal comes from the agent-list-updated the manager sends after the kill completes.
   * `epoch` = the incarnation that issued it: a notice whose epoch is not the listed agent's is dropped (ADR-0475 — a late notice of an old incarnation must not repaint the new one; the next list carries the current status).
   */
  onStatusChanged: (id: string, status: AgentStatus, epoch: number) => void
}

export const useAgentStore = create<AgentState>(set => ({
  agents: [],
  agentsLoaded: false,
  profiles: [],
  profilesLoaded: false,
  selectedAgentId: null,
  daemon: 0,
  daemonReplaced: () =>
    set(s => ({ agents: [], agentsLoaded: false, profiles: [], profilesLoaded: false, selectedAgentId: null, daemon: s.daemon + 1 })),
  setSelectedAgent: id => set({ selectedAgentId: id }),
  setAgents: agents => set({ agents, agentsLoaded: true }),
  setProfiles: profiles => set({ profiles, profilesLoaded: true }),
  onStatusChanged: (id, status, epoch) =>
    set(state => ({
      agents: state.agents.map(a => (a.id === id && a.epoch === epoch ? { ...a, status } : a)),
    })),
}))
