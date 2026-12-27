// The agent tree's rows once other PCs are listed (ADR-0550 · ui-rules R40): this PC's group first, then each listed PC in the list's
//   order with its agents, sorted by the daemon, and a last row for the agents it left out. With no other PC listed the rows are this PC's
//   agents alone — no group.
// ★Rows of another PC are view only★: their ids are not agent ids of this PC, so no command that takes one can be aimed at them.

import type { PeerAgentsPc } from '../../../crates/engram-dashboard-protocol/bindings/PeerAgentsPc'
import type { ListedPc } from '../../store/peerStore'
import type { AgentTreeNode } from './mergeTreeNodes'

export interface PcRow {
  kind: 'pc'
  id: string
  /** `null` = this PC. */
  name: string | null
  /** The daemon's link word; this PC is always `online`. */
  online: string
  children: TreeRow[]
}

export interface RemoteAgentRow {
  kind: 'remote'
  id: string
  name: string
  /** Running there, as of the last list that PC sent. */
  live: boolean
  /** Its PC is connected. */
  connected: boolean
  /** Where mail reaches it: `name@pc`. */
  mail: string
  children: never[]
}

export interface MoreRow {
  kind: 'more'
  id: string
  count: number
  connected: boolean
  children: never[]
}

export type TreeRow = AgentTreeNode | PcRow | RemoteAgentRow | MoreRow

/** The id of this PC's group. */
export const THIS_PC_ROW = 'pc:this'

export function isAgentRow(row: TreeRow): row is AgentTreeNode {
  return row.kind === 'running' || row.kind === 'reserved'
}

function pcRow({ id: pcId, name: pcName, online }: ListedPc, known: PeerAgentsPc | undefined): PcRow {
  const id = `pc:${pcId}`
  const connected = online === 'online'
  const rows: TreeRow[] = (known?.agents ?? []).map(agent => ({
    kind: 'remote',
    // The PC is part of it: two PCs may list the same agent id.
    id: `${id}/${agent.id}`,
    name: agent.name,
    live: agent.state === 'live',
    connected,
    mail: `${agent.name}@${pcName}`,
    children: [],
  }))
  const omitted = known?.omitted ?? 0
  if (omitted > 0) rows.push({ kind: 'more', id: `${id}/more`, count: omitted, connected, children: [] })
  return { kind: 'pc', id, name: pcName, online, children: rows }
}

/** Which PCs, their names and states come from `listed` (the peer state); `agents` only fills the groups of those. */
export function withPcGroups(local: AgentTreeNode[], listed: readonly ListedPc[], agents: ReadonlyMap<string, PeerAgentsPc>): TreeRow[] {
  if (listed.length === 0) return local
  return [
    { kind: 'pc', id: THIS_PC_ROW, name: null, online: 'online', children: local },
    ...listed.map(pc => pcRow(pc, agents.get(pc.id))),
  ]
}
