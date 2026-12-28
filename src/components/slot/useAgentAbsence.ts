// Whether a slot's agent can be used now — the one decision behind the absence cover and the input guard of TerminalSlot · DomSlot ·
//   RichSlot (ADR-0148 decision 1 · ADR-0149 decision 4). A new state that stops an agent from being used is added here only.
// The caller draws the cover and blocks input on the same value (`unavailable`): the cover lets pointer and keys through (`SlotUnavailableVeil`).

import { useEffect, useState } from 'react'

import type { ViewPhase } from '../../api/agentClient'
import { agentClient } from '../../api/clientFactory'
import type { AgentInfo } from '../../api/types'
import { useAgentStore } from '../../store/agentStore'

export interface AgentAbsence {
  /** The agent's row in the daemon's list, `null` when it has none. */
  agent: AgentInfo | null
  /** Ended, or not in the list once the list was received. */
  gone: boolean
  connected: boolean
  /** The subscription cannot produce output: its agent is not attached, or its re-request ladder ran out. */
  subscriptionDown: boolean
  /** Waiting for its runtime adapter — no session yet. */
  preparing: boolean
  /** Any of the above. */
  unavailable: boolean
}

/** `phase` = the phase the caller's own subscription last announced (`null` before the first). No agent id is not "gone". */
export function useAgentAbsence(agentId: string | null, phase: ViewPhase | null): AgentAbsence {
  const agents = useAgentStore(s => s.agents)
  const agent = agentId ? (agents.find(a => a.id === agentId) ?? null) : null
  // ADR-0148: the list is empty before it is received (right after boot or a reconnect) — that is not "gone".
  const agentsLoaded = useAgentStore(s => s.agentsLoaded)
  // ADR-0148: a kill leaves no ended status — the reaper takes the session out of the list, so a missing row counts as gone.
  const gone =
    (agentsLoaded && agentId != null && agent == null) ||
    (agent != null &&
      (agent.status.type === 'Exited' || agent.status.type === 'Killed' || agent.status.type === 'Failed'))

  // The callback fires once with the current state at registration, so no initial sync.
  const [connected, setConnected] = useState(() => agentClient.connectionState === 'connected')
  useEffect(() => agentClient.onConnectionStateChange(s => setConnected(s === 'connected')), [])
  const subscriptionDown = phase === 'detached' || phase === 'error'
  // ADR-0475: read from the status, not the phase — the phase turns 'detached' only after the subscription's connection wait, and input must be off from the first frame.
  const preparing = agent?.status.type === 'Preparing'

  return { agent, gone, connected, subscriptionDown, preparing, unavailable: gone || !connected || subscriptionDown || preparing }
}
