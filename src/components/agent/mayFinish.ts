// What the lists show once an agent action worked — the line of an action whose answer was lost ("… may still finish") goes by it. Pure.
// Each is made before the action is sent: some compare with the lists of then.

import type { AgentInfo, AgentProfile } from '../../api/types'

export interface AgentLists {
  agents: readonly AgentInfo[]
  profiles: readonly AgentProfile[]
}

/** Whether `now` shows that the action worked. */
export type ShownByLists = (now: AgentLists) => boolean

const profileOf = ({ profiles }: AgentLists, id: string) => profiles.find(profile => profile.id === id)

export function activateShown(id: string): ShownByLists {
  return ({ agents }) => agents.some(agent => agent.id === id && (agent.status.type === 'Running' || agent.status.type === 'Preparing'))
}

/**
 * `Exiting` is still on its way. An agent started again since is another incarnation (`epoch`): the stopped one is gone. `epochs` = the one the
 * stop was for, and an older one the list still showed at the press — a list that has not moved on from it says nothing.
 */
export function stopShown(id: string, epochs: readonly (number | undefined)[]): ShownByLists {
  const up: ReadonlySet<AgentInfo['status']['type']> = new Set(['Preparing', 'Running', 'Exiting'])
  return ({ agents }) => !agents.some(agent => agent.id === id && epochs.includes(agent.epoch) && up.has(agent.status.type))
}

export function deleteShown(id: string): ShownByLists {
  return now => profileOf(now, id) === undefined
}

/** Any other name than before counts: the daemon may keep it in another spelling. */
export function renameShown(id: string, name: string, before: AgentLists): ShownByLists {
  const old = profileOf(before, id)?.display_name ?? null
  return now => {
    const profile = profileOf(now, id)
    return profile !== undefined && (profile.display_name === name || (profile.display_name ?? null) !== old)
  }
}

export function moveShown(id: string, parentId: string | null): ShownByLists {
  return now => {
    const profile = profileOf(now, id)
    return profile !== undefined && (profile.parent_id ?? null) === parentId
  }
}

/** The lost answer names no copy: a new agent in the same folder counts as it. */
export function duplicateShown(id: string, before: AgentLists): ShownByLists {
  const cwd = profileOf(before, id)?.cwd
  const known = new Set(before.profiles.map(profile => profile.id))
  return ({ profiles }) => profiles.some(profile => !known.has(profile.id) && profile.cwd === cwd)
}
