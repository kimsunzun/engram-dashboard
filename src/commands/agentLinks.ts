// The agent-link rule (PRD SD17) every agent-name link follows — the library detail pane's agent lines, the preset editor's card and the reference
//   graph's agent nodes: that agent's preset window if open, its open preset slot, its agent tree row (`agentTree.select`, fixed contact point
//   CP5 — registered by the agent tree), else nothing changes and the caller says so at the spot. Nothing new is opened.
// The first two are the shell's step (`api/agentPlace.ts`). The row is looked for in this window; a light window has no tree, so there the shell
//   asks the tab windows for it, which answer below (`installAgentRowAnswers`).
// ADR-0591

import { showAgentPlace, type AgentPlace } from '../api/agentPlace'
import { focusLast } from '../api/libraryScreenCommand'
import { listenThen, windowIpc } from '../api/shellMirror'
import { isPhone } from '../device/phone'
import type { RowAsk } from '../../src-tauri/bindings/RowAsk'
import { getCommand, runAsHuman } from './registry'

/** The agent tree's row select (CP5): `{agent}` = the agent id, answering `{selected}` — false = no tree here or no such row. */
export const AGENT_ROW_COMMAND = 'agentTree.select'

const EVT_SHOW_ROW = 'agent-tree:show-row'

/** Selects the agent's row in this window's tree as a person's press; false = no tree here, or no such row. */
async function selectRow(agentId: string): Promise<boolean> {
  // CP5: not registered (no agent tree in this window yet) counts as not shown, as `selected: false` does.
  if (getCommand(AGENT_ROW_COMMAND) === undefined) return false
  const answer = await runAsHuman(AGENT_ROW_COMMAND, { agent: agentId })
  return typeof answer === 'object' && answer !== null && (answer as { selected?: unknown }).selected === true
}

/** The agent-link rule for `agentId` (an agent id): what came forward, `none` = nothing changed — say so. Rejects with the refusal of the step that ran. */
export async function showAgentLink(agentId: string): Promise<AgentPlace> {
  // A phone opens no preset window.
  const place = isPhone() ? ((await focusLast(agentId)) ? 'slot' : 'none') : await showAgentPlace(agentId)
  if (place !== 'none') return place
  return (await selectRow(agentId)) ? 'row' : 'none'
}

/** A tab window's answers to the shell's question for an agent's row, asked for a light window. Returns the disposer. */
export function installAgentRowAnswers(): () => void {
  return listenThen(
    {
      tag: 'agentLinks',
      event: EVT_SHOW_ROW,
      listen: windowIpc.listen,
      onEvent: payload => {
        const { agent, ask } = payload as RowAsk
        void selectRow(agent)
          .catch((e: unknown) => {
            console.warn('[agentLinks] selecting the row failed:', e)
            return false
          })
          .then(shown => windowIpc.invoke<void>('agent_row_shown', { ask, shown }))
          .catch((e: unknown) => console.warn('[agentLinks] agent_row_shown failed:', e))
      },
      deaf: "a light window's agent link does not find this window's agent tree",
    },
    () => {},
  )
}
