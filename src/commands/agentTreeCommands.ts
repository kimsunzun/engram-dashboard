// `agentTree.select` (fixed contact point CP5): selects an agent's row in this window's agent tree — the fallback step of the
//   agent-link rule (`agentLinks.ts`, PRD SD17) and the LLM's way to point the person at an agent. The trees mounted in this
//   window offer their row select here (`offerAgentRowSelect`); the registry holds no tree state (ADR-0055).
// It carries `help`, so the bus reaches it — in the window the shell picks for the envelope (`renderModeCommands.ts` head):
//   a window that shows no tree, or whose shown tree has no such row, answers `selected: false` and changes nothing.
// ADR-0055
// ADR-0503 d6: `agent` is marked (`agentArgs`), so on the bus the daemon resolves a name to the id before `run`; an in-window call
//   skips the daemon and stays id-only — `run` keeps its id check.

import { t } from '../i18n'
import { AGENT_ROW_COMMAND } from './agentLinks'
import { CommandFailure, register } from './registry'

/**
 * A mounted tree's row select: when the tree is shown (not in a hidden tab) and has `agentId`'s row, selects and scrolls to it —
 * moving the keyboard focus to it when `focus` — and answers true; else changes nothing and answers false.
 */
export type AgentRowSelect = (agentId: string, focus: boolean) => boolean

const offered = new Set<AgentRowSelect>()

/** Offers a mounted tree's row select to `agentTree.select`; returns the withdrawal (on unmount). */
export function offerAgentRowSelect(select: AgentRowSelect): () => void {
  offered.add(select)
  return () => {
    offered.delete(select)
  }
}

const AGENT_ID = /^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/i

register({
  id: AGENT_ROW_COMMAND,
  title: () => t('agentTree.selectCommand'),
  category: 'agent',
  help: {
    summary:
      "Selects an agent's row in the agent tree shown in the window that runs it and scrolls it into view. Reply = {selected}: false when that window shows no agent tree or the tree has no row for the agent (nothing changed). NOT_FOUND / CONFLICT (candidates) = no agent or several agents by that name.",
    effect: 'write',
    args: {
      agent: {
        type: 'string',
        description: 'An agent: a name or id over the daemon bus (the daemon resolves the name); the id (a UUID) in an in-window __engramCmd call.',
      },
    },
    required: ['agent'],
    agentArgs: ['agent'],
  },
  run: (args, context) => {
    const agent = typeof args?.agent === 'string' ? args.agent.trim() : args?.agent
    // The daemon resolves only a string `agent` (`resolve_agent_args`), so a non-string can come over the bus too — not worded by the in-window rule.
    if (typeof agent !== 'string') {
      throw new CommandFailure(
        'INVALID_ARGUMENT',
        `[${AGENT_ROW_COMMAND}] agent must be a string — an agent name or id (the daemon bus resolves a name; an in-window call takes the id); got ${JSON.stringify(args?.agent)}`,
      )
    }
    if (!AGENT_ID.test(agent)) {
      throw new CommandFailure(
        'INVALID_ARGUMENT',
        `[${AGENT_ROW_COMMAND}] agent takes the agent id (a UUID) in an in-window call — a name resolves only over the daemon bus; got ${JSON.stringify(args?.agent)}`,
      )
    }
    // ADR-0302: only a person's call moves the keyboard focus — an LLM's never takes it from what the person is typing in.
    const focus = context?.human === true
    // A hidden tree answers false, so the first tree that answers true is a shown one.
    for (const select of offered) {
      if (select(agent, focus)) return { selected: true }
    }
    return { selected: false }
  },
})
