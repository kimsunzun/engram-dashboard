// `agentTree.select` (fixed contact point CP5): selects an agent's row in this window's agent tree — the fallback step of the
//   agent-link rule (`agentLinks.ts`, PRD SD17) and the LLM's way to point the person at an agent. The trees mounted in this
//   window offer their rows here (`offerAgentRows`); the registry holds no tree state (ADR-0055).
// It carries `help`, so the bus reaches it — in the window the shell picks for the envelope (`renderModeCommands.ts` head):
//   a window that shows no tree, or whose shown tree has no such row, answers `selected: false` and changes nothing.
// ADR-0055
// ADR-0503 d6: `agent` is marked (`agentArgs`), so on the bus the daemon resolves a name to the id before `run`; an in-window call
//   skips the daemon and stays id-only — `run` keeps its id check.
// `agentTree.rename` and `agentTree.delete` are the keys of the focused row (F2, Del), window-only (no `help`): over the bus an agent is renamed with
//   `agent.rename`, and no command deletes one.

import { t } from '../i18n'
import { AREA } from '../keymap/areas'
import { isMacPlatform } from '../keymap/platform'
import { registerDefaultKeybindings, type DefaultRowInput } from '../keymap/rows'
import { AGENT_ROW_COMMAND } from './agentLinks'
import { isUuid, pageId, quoteArg } from './args'
import { CommandFailure, register, type KeyContext } from './registry'

/** Selects the row it was found for and scrolls to it, moving the keyboard focus to it when `focus`. */
export type AgentRowSelect = (focus: boolean) => void

/** Looks for `agentId`'s row in a mounted tree and changes nothing; null when the tree is not shown (in a hidden tab) or has no such row. */
export type AgentRowFind = (agentId: string) => AgentRowSelect | null

const offered = new Set<AgentRowFind>()

/** Offers a mounted tree's rows to [`findAgentRow`]; returns the withdrawal (on unmount). */
export function offerAgentRows(find: AgentRowFind): () => void {
  offered.add(find)
  return () => {
    offered.delete(find)
  }
}

/** `agentId`'s row in the first tree of this window that finds it — a shown one, for a hidden tree finds none. */
export function findAgentRow(agentId: string): AgentRowSelect | null {
  for (const find of offered) {
    const select = find(agentId)
    if (select !== null) return select
  }
  return null
}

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
        `[${AGENT_ROW_COMMAND}] agent must be a string — an agent name or id (the daemon bus resolves a name; an in-window call takes the id); got ${quoteArg(args?.agent)}`,
      )
    }
    if (!isUuid(agent)) {
      throw new CommandFailure(
        'INVALID_ARGUMENT',
        `[${AGENT_ROW_COMMAND}] agent takes the agent id (a UUID) in an in-window call — a name resolves only over the daemon bus; got ${quoteArg(args?.agent)}`,
      )
    }
    const select = findAgentRow(pageId(agent))
    // ADR-0302: only a person's call moves the keyboard focus — an LLM's never takes it from what the person is typing in.
    select?.(context?.human === true)
    return { selected: select !== null }
  },
})

/** Command ids of the tree's keys. */
export const AGENT_TREE_COMMANDS = { rename: 'agentTree.rename', delete: 'agentTree.delete' } as const

/** What a mounted tree does for its keys: the same as the entries of a row's menu, and nothing where that has no such entry or a dimmed one. */
export interface AgentTreeKeyHandlers {
  /** A person's name field is open in it. */
  naming(): boolean
  /**
   * Opens the name field on the row of `agentId`, absent = the focused row of the tree that holds the focus; `false` = not in this tree, or not now.
   * `byPerson` = the field takes the focus; for an agent no focus moves.
   */
  rename(agentId: string | undefined, byPerson: boolean): boolean
  /** Asks the person whether to delete the agent of the focused row; `false` as for `rename`. */
  delete(): boolean
}

const trees = new Set<{ readonly current: AgentTreeKeyHandlers }>()

/** Hands the keys to a mounted tree, by a ref to its handlers of the latest render; returns the withdrawal (on unmount). */
export function attachAgentTreeKeys(handlers: { readonly current: AgentTreeKeyHandlers }): () => void {
  trees.add(handlers)
  return () => {
    trees.delete(handlers)
  }
}

/** The focus is on the tree or a row of it, not on what a row holds (the name field): the target of a key is the focused element. */
const onTreeItself = ({ target }: KeyContext): boolean =>
  target !== null && target.matches('[role="tree"], [role="treeitem"]') && target.closest('[data-agent-list]') !== null

register({
  id: AGENT_TREE_COMMANDS.rename,
  title: () => t('agent.rowRename'),
  category: 'agent',
  when: onTreeItself,
  oncePerPress: true,
  run: (args, context) => {
    const agent = args?.agent ?? undefined
    if (agent !== undefined && !isUuid(agent)) {
      throw new CommandFailure('INVALID_ARGUMENT', `[${AGENT_TREE_COMMANDS.rename}] agent takes the agent id (a UUID); got ${quoteArg(agent)}`)
    }
    const byPerson = context?.human === true
    if (!byPerson && [...trees].some(tree => tree.current.naming())) {
      throw new CommandFailure(
        'CONFLICT',
        `[${AGENT_TREE_COMMANDS.rename}] a person is naming an agent in the tree; call again once that is done, or rename with agent.rename {target, name}`,
      )
    }
    return [...trees].some(tree => tree.current.rename(agent === undefined ? undefined : pageId(agent), byPerson))
  },
})

register({
  id: AGENT_TREE_COMMANDS.delete,
  title: () => t('agent.rowCancelReserved'),
  category: 'agent',
  when: onTreeItself,
  oncePerPress: true,
  run: (_args, context) => {
    // As `libraryScreen.delete` (ADR-0581): the question is a dialog over the whole window, so an agent brings up none.
    if (context?.human !== true) {
      throw new CommandFailure(
        'CONFLICT',
        `[${AGENT_TREE_COMMANDS.delete}] asks the person in this window, so only a person's key runs it; no command deletes an agent — ask the person to do it`,
      )
    }
    return [...trees].some(tree => tree.current.delete())
  },
})

/**
 * ADR-0568: F2 and Del as in File Explorer and VS Code's explorer; Shift+Del too, as in the library list (`libraryKeyRows`), and no rows on a Mac, as
 * there. In a terminal both keys are the program's: these rows are the tree's alone.
 */
export function agentTreeKeyRows(mac: boolean): DefaultRowInput[] {
  if (mac) return []
  return [
    { key: 'f2', area: AREA.agentlist, command: AGENT_TREE_COMMANDS.rename },
    { key: 'delete', area: AREA.agentlist, command: AGENT_TREE_COMMANDS.delete },
    { key: 'shift+delete', area: AREA.agentlist, command: AGENT_TREE_COMMANDS.delete },
  ]
}

registerDefaultKeybindings(agentTreeKeyRows(isMacPlatform()))
