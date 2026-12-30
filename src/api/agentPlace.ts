// "Go to location" on an agent, the shell's part (`show_agent_place`, `src-tauri/src/agent_place.rs`): its open preset window, else its preset slot; for a
//   light window also its row in a tab window's agent tree. A PC only.
// ADR-0591

import { invoke } from '@tauri-apps/api/core'

import type { AgentPlace } from '../../src-tauri/bindings/AgentPlace'
import { invokeRefusal } from './invokeRefusal'

export type { AgentPlace }

/** `agentId` = an agent id, not a name. Rejects as `invokeRefusal` says. */
export async function showAgentPlace(agentId: string): Promise<AgentPlace> {
  try {
    return await invoke<AgentPlace>('show_agent_place', { agent: agentId })
  } catch (e) {
    throw invokeRefusal('show_agent_place', e)
  }
}
