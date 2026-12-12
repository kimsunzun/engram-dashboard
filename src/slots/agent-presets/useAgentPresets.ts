// The agent preset slot's data hook (TRD §1-10 "Agent preset slot shell"): an agent's `agent.presets` view, its launch check
//   (`agent.launchBlocks`) and the library's root generation, all through the library screens' one cache (`libraryQueries`) — so
//   the library re-fetch causes (`useLibraryTriggers`: library, agent list or profile list changed, link back, slot visible,
//   window focus) re-read them too (ADR-0426). The host mounts those triggers; this hook only reads.

import type { AgentLaunchBlocksOk, AgentPresetsOk } from '../../api/busTypes'
import type { RootGeneration } from '../../components/preset/presetDraft'
import { useAgentLaunchBlocks, useAgentPresetsView, useLibraryStatus, type LibraryQuery } from '../library/libraryQueries'

export interface AgentPresets {
  view: LibraryQuery<AgentPresetsOk>
  blocks: LibraryQuery<AgentLaunchBlocksOk>
  /** `library.status` `root_generation` — what an agent preset edit sends as `root_generation`; `null` until it is known. */
  rootGeneration: RootGeneration | null
}

/** The reads of one agent (an agent id). */
export function useAgentPresets(agentId: string): AgentPresets {
  const view = useAgentPresetsView(agentId)
  const blocks = useAgentLaunchBlocks(agentId)
  const rootGeneration = useLibraryStatus().data?.root_generation ?? null
  return { view, blocks, rootGeneration }
}
