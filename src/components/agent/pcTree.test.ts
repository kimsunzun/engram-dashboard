// ADR-0550: which rows the agent tree has once other PCs are listed.

import { describe, expect, it } from 'vitest'

import type { PeerAgentsPc } from '../../../crates/engram-dashboard-protocol/bindings/PeerAgentsPc'
import type { AgentTreeNode } from './mergeTreeNodes'
import type { ListedPc } from '../../store/peerStore'
import { isAgentRow, THIS_PC_ROW, withPcGroups, type PcRow } from './pcTree'

const local = [{ id: 'a1', kind: 'running', children: [] }] as unknown as AgentTreeNode[]

function pc(name: string, online = 'online'): ListedPc {
  return { id: `id-${name}`, name, online }
}

function rowsOf(...pcs: PeerAgentsPc[]): Map<string, PeerAgentsPc> {
  return new Map(pcs.map(one => [one.id, one]))
}

describe('withPcGroups', () => {
  it('no other PC listed → the agents alone, the same array', () => {
    expect(withPcGroups(local, [], rowsOf({ id: 'id-gone', agents: [], omitted: 3 }))).toBe(local)
  })

  it("this PC first, then each listed PC in the list's order, its agents with their mail address, then the count left out", () => {
    const agents = [
      { id: 'x', name: 'builder', state: 'live' },
      { id: 'y', name: 'tester', state: 'sleeping' },
    ]
    const rows = withPcGroups(
      local,
      [pc('office'), pc('home', 'offline')],
      rowsOf({ id: 'id-home', agents: [agents[1]], omitted: 0 }, { id: 'id-office', agents, omitted: 7 }),
    )
    expect(rows.map(row => row.id)).toEqual([THIS_PC_ROW, 'pc:id-office', 'pc:id-home'])
    expect((rows[0] as PcRow).children).toBe(local)
    expect((rows[1] as PcRow).children).toEqual([
      { kind: 'remote', id: 'pc:id-office/x', name: 'builder', live: true, connected: true, mail: 'builder@office', children: [] },
      { kind: 'remote', id: 'pc:id-office/y', name: 'tester', live: false, connected: true, mail: 'tester@office', children: [] },
      { kind: 'more', id: 'pc:id-office/more', count: 7, connected: true, children: [] },
    ])
    // The same agent id on another PC is another row.
    expect((rows[2] as PcRow).children).toMatchObject([{ id: 'pc:id-home/y', connected: false }])
    expect(rows.some(isAgentRow)).toBe(false)
  })

  it('a listed PC whose rows have not come has an empty group; rows of a PC that is not listed are left out', () => {
    const rows = withPcGroups(local, [pc('new')], rowsOf({ id: 'id-gone', agents: [{ id: 'x', name: 'x', state: 'live' }], omitted: 0 }))
    expect(rows.slice(1)).toEqual([{ kind: 'pc', id: 'pc:id-new', name: 'new', online: 'online', children: [] }])
  })
})
