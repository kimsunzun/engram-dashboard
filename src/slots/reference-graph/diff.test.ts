import { describe, expect, it } from 'vitest'

import { diffGraph } from './diff'
import { indexGraph } from './graphModel'
import { edge, sampleReply } from './testing/graphFixtures'

describe('diffGraph', () => {
  const before = indexGraph(sampleReply())

  it('the first graph is structural', () => {
    expect(diffGraph(null, before)).toEqual({ structural: true, changed: [] })
  })

  it('a rev-only change is not structural and names the node', () => {
    const reply = sampleReply()
    reply.nodes = reply.nodes.map(n => (n.id === 'lib/CLAUDE.md' ? { ...n, rev: 'r2' } : n))
    expect(diffGraph(before, indexGraph(reply))).toEqual({ structural: false, changed: ['lib/CLAUDE.md'] })
  })

  it('a problem or name change is data, not structure', () => {
    const reply = sampleReply()
    reply.nodes = reply.nodes.map(n =>
      n.id === 'lib/hooks/h1'
        ? { ...n, problem: { code: 'hook-invalid', args: {} } }
        : n.id === 'lib/skills/s1'
          ? { ...n, name: 'renamed' }
          : n,
    )
    expect(diffGraph(before, indexGraph(reply))).toEqual({ structural: false, changed: ['lib/skills/s1', 'lib/hooks/h1'] })
  })

  it('an edge problem change keeps the structure (the edge id has no problem in it)', () => {
    const reply = sampleReply()
    reply.edges = reply.edges.map(e => (e.to === 'lib/hooks/h1' ? { ...e, problem: { code: 'not-found', args: {} } } : e))
    expect(diffGraph(before, indexGraph(reply)).structural).toBe(false)
  })

  it('an added edge or node is structural', () => {
    const more = sampleReply()
    more.edges = [...more.edges, edge('agent:beta', 'lib/p1.preset.yaml', 'attach')]
    expect(diffGraph(before, indexGraph(more)).structural).toBe(true)
    const fewer = sampleReply()
    fewer.nodes = fewer.nodes.filter(n => n.id !== 'lib/old.md')
    expect(diffGraph(before, indexGraph(fewer)).structural).toBe(true)
  })

  it('a harness tag change on an edge is structural (it is part of the edge id)', () => {
    const reply = sampleReply()
    reply.edges = reply.edges.map(e => (e.to === 'lib/hooks/h1' ? { ...e, harness: 'codex' } : e))
    expect(diffGraph(before, indexGraph(reply)).structural).toBe(true)
  })
})
