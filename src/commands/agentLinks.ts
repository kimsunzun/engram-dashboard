// The agent-link rule (PRD SD17) every agent-name link follows — the library detail pane's agent lines and the reference graph's agent
//   nodes: that agent's open preset slot (`slot.focusLast`), else its agent tree row (`agentTree.select`, fixed contact point CP5 —
//   registered by the agent tree), else nothing changes and the caller says so at the spot. No new slot is opened.
// Both steps are commands the LLM sends too (`slot.focusLast` on the bus, `agentTree.select` through `__engramCmd`).

import { focusLast } from '../api/libraryScreenCommand'
import { getCommand, runAsHuman } from './registry'

/** The agent tree's row select (CP5): `{agent}` = the agent id, answering `{selected}` — false = no tree here or no such row. */
export const AGENT_ROW_COMMAND = 'agentTree.select'

/** What the rule came to: the preset slot shown, the tree row selected, or neither (nothing changed — say so). */
export type AgentLinkOutcome = 'slot' | 'row' | 'none'

function selected(answer: unknown): boolean {
  return typeof answer === 'object' && answer !== null && (answer as { selected?: unknown }).selected === true
}

/** The agent-link rule for `agentId` (an agent id); rejects with the refusal of the command that ran. */
export async function showAgentLink(agentId: string): Promise<AgentLinkOutcome> {
  if (await focusLast(agentId)) return 'slot'
  // CP5: not registered (no agent tree in this window yet) counts as not shown, as `selected: false` does.
  if (getCommand(AGENT_ROW_COMMAND) === undefined) return 'none'
  return selected(await runAsHuman(AGENT_ROW_COMMAND, { agent: agentId })) ? 'row' : 'none'
}
