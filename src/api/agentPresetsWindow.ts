// The agent tree's "Presets…" (`show_agent_presets`, `src-tauri/src/pc/commands/agent_presets.rs`): the agent's preset window, opened or brought forward. The
//   LLM's way to the same function is the bus `agentPresets.open`.
// On a phone the shell opens no window: a preset area comes into the first empty one, and it refuses (`CONFLICT`) when none is.
// ADR-0591

import { invoke } from '@tauri-apps/api/core'

import { invokeRefusal } from './invokeRefusal'
import { inWindowPx, type BlockAnchor } from './windowAnchor'

/** `agentId` = an agent id, not a name; `anchor` = the agent tree row's rectangle in page px, `null` = not anchored. Rejects as `invokeRefusal` says. */
export async function showAgentPresets(agentId: string, anchor: BlockAnchor | null): Promise<void> {
  try {
    await invoke<void>('show_agent_presets', { agent: agentId, anchor: inWindowPx(anchor) })
  } catch (e) {
    throw invokeRefusal('show_agent_presets', e)
  }
}
