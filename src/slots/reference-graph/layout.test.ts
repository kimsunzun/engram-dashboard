import { describe, expect, it } from 'vitest'

import { indexGraph } from './graphModel'
import { layoutGraph, lerpPositions, NODE_HEIGHT } from './layout'
import { edge, node, sampleReply } from './testing/graphFixtures'

describe('layoutGraph', () => {
  it('ranks left to right: agent, preset, nested preset, item', () => {
    const pos = layoutGraph(indexGraph(sampleReply()))
    const x = (id: string) => pos.get(id)!.x
    expect(x('agent:alpha')).toBeLessThan(x('lib/p1.preset.yaml'))
    expect(x('lib/p1.preset.yaml')).toBeLessThan(x('lib/nested.preset.yaml'))
    expect(x('lib/nested.preset.yaml')).toBeLessThan(x('lib/skills/s1'))
    expect(x('agent:beta')).toBeLessThan(x('lib/p2.preset.yaml'))
    expect(x('lib/p2.preset.yaml')).toBeLessThan(x('lib/hooks/h1'))
  })

  it('places an unlinked unused item in a block below the item column', () => {
    const g = indexGraph(sampleReply())
    const pos = layoutGraph(g)
    const old = pos.get('lib/old.md')!
    const others = [...pos].filter(([id]) => id !== 'lib/old.md').map(([, p]) => p)
    const bottom = Math.max(...others.map(p => p.y + NODE_HEIGHT))
    expect(old.y).toBeGreaterThan(bottom)
    const itemIds = ['lib/CLAUDE.md', 'lib/skills/s1', 'lib/hooks/h1', 'lib/settings.json']
    expect(old.x).toBe(Math.max(...itemIds.map(id => pos.get(id)!.x)))
  })

  it('keeps an unused preset that refers to items in the dagre layout, not in the block', () => {
    const g = indexGraph({
      nodes: [node('lib/u.preset.yaml', 'Preset', { used: null }), node('lib/a.md', 'Instruction')],
      edges: [edge('lib/u.preset.yaml', 'lib/a.md')],
    })
    const pos = layoutGraph(g)
    expect(pos.get('lib/u.preset.yaml')!.x).toBeLessThan(pos.get('lib/a.md')!.x)
  })

  it('lays out several unused items as a grid and a graph of only unused items from the origin', () => {
    const g = indexGraph({
      nodes: ['a', 'b', 'c', 'd'].map(n => node(`lib/${n}.md`, 'Instruction', { used: null })),
      edges: [],
    })
    const pos = layoutGraph(g)
    expect(pos.get('lib/a.md')).toEqual({ x: 0, y: 0 })
    expect(new Set([...pos.values()].map(p => p.y)).size).toBe(2)
  })

  it('lerpPositions moves from start to end; a new node starts at its end', () => {
    const from = new Map([['a', { x: 0, y: 0 }]])
    const to = new Map([
      ['a', { x: 100, y: 50 }],
      ['b', { x: 10, y: 10 }],
    ])
    const half = lerpPositions(from, to, 0.5)
    expect(half.get('a')).toEqual({ x: 50, y: 25 })
    expect(half.get('b')).toEqual({ x: 10, y: 10 })
  })
})
