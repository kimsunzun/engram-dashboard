import { describe, expect, it } from 'vitest'

import { indexGraph } from './graphModel'
import { layoutGraph, lerpPositions, lerpRoutes, NODE_HEIGHT, NODE_WIDTH, type XY } from './layout'
import { edgePoints, routedPath } from './RoutedEdge'
import { edge, node, rankSkipReply, sampleReply } from './testing/graphFixtures'
import { samplePath } from './testing/samplePath'

const inBox = (p: XY, box: XY) =>
  p.x >= box.x && p.x <= box.x + NODE_WIDTH && p.y >= box.y && p.y <= box.y + NODE_HEIGHT

function onBorder(p: XY, box: XY): boolean {
  const e = 0.01
  const inside =
    p.x >= box.x - e && p.x <= box.x + NODE_WIDTH + e && p.y >= box.y - e && p.y <= box.y + NODE_HEIGHT + e
  const sideX = Math.abs(p.x - box.x) < e || Math.abs(p.x - box.x - NODE_WIDTH) < e
  const sideY = Math.abs(p.y - box.y) < e || Math.abs(p.y - box.y - NODE_HEIGHT) < e
  return inside && (sideX || sideY)
}

describe('layoutGraph', () => {
  it('ranks left to right: agent, preset, nested preset, item', () => {
    const pos = layoutGraph(indexGraph(sampleReply())).positions
    const x = (id: string) => pos.get(id)!.x
    expect(x('agent:alpha')).toBeLessThan(x('lib/p1.preset.yaml'))
    expect(x('lib/p1.preset.yaml')).toBeLessThan(x('lib/nested.preset.yaml'))
    expect(x('lib/nested.preset.yaml')).toBeLessThan(x('lib/skills/s1'))
    expect(x('agent:beta')).toBeLessThan(x('lib/p2.preset.yaml'))
    expect(x('lib/p2.preset.yaml')).toBeLessThan(x('lib/hooks/h1'))
  })

  it('places an unlinked unused item in a block below the item column', () => {
    const g = indexGraph(sampleReply())
    const pos = layoutGraph(g).positions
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
    const pos = layoutGraph(g).positions
    expect(pos.get('lib/u.preset.yaml')!.x).toBeLessThan(pos.get('lib/a.md')!.x)
  })

  it('lays out several unused items as a grid and a graph of only unused items from the origin', () => {
    const g = indexGraph({
      nodes: ['a', 'b', 'c', 'd'].map(n => node(`lib/${n}.md`, 'Instruction', { used: null })),
      edges: [],
    })
    const pos = layoutGraph(g).positions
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

  it('keeps a route for each edge, from the source border to the target border', () => {
    const g = indexGraph(sampleReply())
    const { positions, routes } = layoutGraph(g)
    expect(routes.size).toBe(g.edges.length)
    for (const e of g.edges) {
      const route = routes.get(e.id)!
      expect(route.length).toBeGreaterThanOrEqual(3)
      expect(onBorder(route[0], positions.get(e.row.from)!)).toBe(true)
      expect(onBorder(route[route.length - 1], positions.get(e.row.to)!)).toBe(true)
      const right = positions.get(e.row.from)!.x + NODE_WIDTH
      for (const p of route.slice(1, -1)) expect(p.x > right && p.x < positions.get(e.row.to)!.x).toBe(true)
    }
  })

  it('routes an edge that skips a rank through the gaps of the rank between, and the drawn curve stays out of its boxes', () => {
    const g = indexGraph(rankSkipReply())
    const { positions, routes } = layoutGraph(g)
    const from = positions.get('agent:reviewer')!
    const to = positions.get('lib/common-skills.preset.yaml')!
    const between = [...positions.values()].filter(p => p.x > from.x + NODE_WIDTH && p.x + NODE_WIDTH < to.x)
    // base-rules is in the rank between, which is what made the old handle-to-handle curve look like it left base-rules.
    expect(between).toContainEqual(positions.get('lib/base-rules.preset.yaml'))

    const skip = g.edges.find(e => e.row.from === 'agent:reviewer' && e.row.to === 'lib/common-skills.preset.yaml')!
    const interior = routes.get(skip.id)!.slice(1, -1)
    const inRank = interior.filter(p => between.some(box => p.x >= box.x && p.x <= box.x + NODE_WIDTH))
    expect(inRank.length).toBeGreaterThan(0)
    for (const p of interior) for (const box of between) expect(inBox(p, box)).toBe(false)

    const { path } = routedPath([
      { x: from.x + NODE_WIDTH, y: from.y + NODE_HEIGHT / 2 },
      ...interior,
      { x: to.x, y: to.y + NODE_HEIGHT / 2 },
    ])
    for (const p of samplePath(path)) for (const box of between) expect(inBox(p, box)).toBe(false)
  })

  it('lerpRoutes moves point by point, resamples a route of another length, and puts a new edge at its end', () => {
    const from = new Map([
      ['same', [{ x: 0, y: 0 }, { x: 10, y: 0 }, { x: 20, y: 0 }]],
      ['longer', [{ x: 0, y: 0 }, { x: 40, y: 0 }]],
    ])
    const to = new Map([
      ['same', [{ x: 0, y: 10 }, { x: 10, y: 10 }, { x: 20, y: 10 }]],
      ['longer', [{ x: 0, y: 0 }, { x: 0, y: 0 }, { x: 0, y: 0 }]],
      ['new', [{ x: 5, y: 5 }, { x: 6, y: 6 }]],
    ])
    expect(lerpRoutes(from, to, 0.5).get('same')).toEqual([{ x: 0, y: 5 }, { x: 10, y: 5 }, { x: 20, y: 5 }])
    expect(lerpRoutes(from, to, 0).get('longer')).toEqual([{ x: 0, y: 0 }, { x: 20, y: 0 }, { x: 40, y: 0 }])
    expect(lerpRoutes(from, to, 0).get('new')).toEqual(to.get('new'))
  })
})

describe('a backward edge (a preset cycle)', () => {
  // agent → a → b → a: dagre reverses b → a, so its route runs right to left, against both fixed handles.
  const reply = {
    nodes: [node('agent:alpha', 'Agent'), node('lib/a.yaml', 'Preset', { name: 'a' }), node('lib/b.yaml', 'Preset', { name: 'b' })],
    edges: [
      edge('agent:alpha', 'lib/a.yaml', 'attach'),
      edge('lib/a.yaml', 'lib/b.yaml', 'nest'),
      edge('lib/b.yaml', 'lib/a.yaml', 'nest', { problem: { code: 'preset-cycle', args: {} } }),
    ],
  }

  it("stays out of both end nodes' bodies — it keeps dagre's border ends instead of the handles", () => {
    const g = indexGraph(reply)
    const { positions, routes } = layoutGraph(g)
    const back = g.edges.find(e => e.row.from === 'lib/b.yaml')!
    const route = routes.get(back.id)!
    const from = positions.get('lib/b.yaml')!
    const to = positions.get('lib/a.yaml')!
    expect(route[route.length - 1].x, 'dagre routes it right to left').toBeLessThan(route[0].x)
    const sourceHandle = { x: from.x + NODE_WIDTH, y: from.y + NODE_HEIGHT / 2 }
    const targetHandle = { x: to.x, y: to.y + NODE_HEIGHT / 2 }
    const strictlyInside = (p: XY, box: XY) =>
      p.x > box.x + 1 && p.x < box.x + NODE_WIDTH - 1 && p.y > box.y + 1 && p.y < box.y + NODE_HEIGHT - 1
    const curve = samplePath(routedPath(edgePoints(sourceHandle, targetHandle, route)).path, 128)
    for (const p of curve) {
      expect(strictlyInside(p, from), `inside b at ${p.x},${p.y}`).toBe(false)
      expect(strictlyInside(p, to), `inside a at ${p.x},${p.y}`).toBe(false)
    }
  })

  it('a forward edge still runs from handle to handle', () => {
    const route = [
      { x: 10, y: 0 },
      { x: 50, y: 5 },
      { x: 90, y: 0 },
    ]
    expect(edgePoints({ x: 0, y: 1 }, { x: 100, y: 2 }, route)).toEqual([{ x: 0, y: 1 }, { x: 50, y: 5 }, { x: 100, y: 2 }])
  })
})
