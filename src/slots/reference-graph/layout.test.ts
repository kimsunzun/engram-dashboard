import { describe, expect, it } from 'vitest'

import type { GraphNodeRow } from '../../api/busTypes'
import { indexGraph } from './graphModel'
import { layoutGraph, lerpPositions, lerpRoutes, MAX_NODE_WIDTH, MIN_NODE_WIDTH, NODE_HEIGHT, sameWidths, type NodeBox, type XY } from './layout'
import { edgePoints, routedPath } from './RoutedEdge'
import { edge, node, rankSkipReply, sampleReply } from './testing/graphFixtures'
import { samplePath } from './testing/samplePath'

/** Stands for the measured texts: the columns of the fixtures get different widths. */
const byName = (row: GraphNodeRow) => 90 + 8 * row.name.length

const inBox = (p: XY, box: NodeBox) =>
  p.x >= box.x && p.x <= box.x + box.width && p.y >= box.y && p.y <= box.y + NODE_HEIGHT

function onBorder(p: XY, box: NodeBox): boolean {
  const e = 0.01
  const inside =
    p.x >= box.x - e && p.x <= box.x + box.width + e && p.y >= box.y - e && p.y <= box.y + NODE_HEIGHT + e
  const sideX = Math.abs(p.x - box.x) < e || Math.abs(p.x - box.x - box.width) < e
  const sideY = Math.abs(p.y - box.y) < e || Math.abs(p.y - box.y - NODE_HEIGHT) < e
  return inside && (sideX || sideY)
}

describe('layoutGraph', () => {
  it('ranks left to right: agent, preset, nested preset, item', () => {
    const pos = layoutGraph(indexGraph(sampleReply()), byName).positions
    const x = (id: string) => pos.get(id)!.x
    expect(x('agent:alpha')).toBeLessThan(x('lib/p1.preset.yaml'))
    expect(x('lib/p1.preset.yaml')).toBeLessThan(x('lib/nested.preset.yaml'))
    expect(x('lib/nested.preset.yaml')).toBeLessThan(x('lib/skills/s1'))
    expect(x('agent:beta')).toBeLessThan(x('lib/p2.preset.yaml'))
    expect(x('lib/p2.preset.yaml')).toBeLessThan(x('lib/hooks/h1'))
  })

  it('places an unlinked unused item in a block below the item column', () => {
    const g = indexGraph(sampleReply())
    const pos = layoutGraph(g, byName).positions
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
    const pos = layoutGraph(g, byName).positions
    expect(pos.get('lib/u.preset.yaml')!.x).toBeLessThan(pos.get('lib/a.md')!.x)
  })

  it('lays out several unused items as a grid and a graph of only unused items from the origin', () => {
    const g = indexGraph({
      nodes: ['a', 'b', 'c', 'd'].map(n => node(`lib/${n}.md`, 'Instruction', { used: null })),
      edges: [],
    })
    const pos = layoutGraph(g, byName).positions
    expect(pos.get('lib/a.md')).toMatchObject({ x: 0, y: 0 })
    expect(new Set([...pos.values()].map(p => p.y)).size).toBe(2)
  })

  it('lerpPositions moves and widens from start to end; a new node starts at its end', () => {
    const from = new Map([['a', { x: 0, y: 0, width: 100 }]])
    const to = new Map([
      ['a', { x: 100, y: 50, width: 200 }],
      ['b', { x: 10, y: 10, width: 120 }],
    ])
    const half = lerpPositions(from, to, 0.5)
    expect(half.get('a')).toEqual({ x: 50, y: 25, width: 150 })
    expect(half.get('b')).toEqual({ x: 10, y: 10, width: 120 })
  })

  it('keeps a route for each edge, from the source border to the target border', () => {
    const g = indexGraph(sampleReply())
    const { positions, routes } = layoutGraph(g, byName)
    expect(routes.size).toBe(g.edges.length)
    for (const e of g.edges) {
      const route = routes.get(e.id)!
      expect(route.length).toBeGreaterThanOrEqual(3)
      expect(onBorder(route[0], positions.get(e.row.from)!)).toBe(true)
      expect(onBorder(route[route.length - 1], positions.get(e.row.to)!)).toBe(true)
      const right = positions.get(e.row.from)!.x + positions.get(e.row.from)!.width
      for (const p of route.slice(1, -1)) expect(p.x > right && p.x < positions.get(e.row.to)!.x).toBe(true)
    }
  })

  it('routes an edge that skips a rank through the gaps of the rank between, and the drawn curve stays out of its boxes', () => {
    const g = indexGraph(rankSkipReply())
    const { positions, routes } = layoutGraph(g, byName)
    const from = positions.get('agent:reviewer')!
    const to = positions.get('lib/common-skills.preset.yaml')!
    const between = [...positions.values()].filter(p => p.x > from.x + from.width && p.x + p.width < to.x)
    // base-rules is in the rank between, which is what made the old handle-to-handle curve look like it left base-rules.
    expect(between).toContainEqual(positions.get('lib/base-rules.preset.yaml'))

    const skip = g.edges.find(e => e.row.from === 'agent:reviewer' && e.row.to === 'lib/common-skills.preset.yaml')!
    const interior = routes.get(skip.id)!.slice(1, -1)
    const inRank = interior.filter(p => between.some(box => p.x >= box.x && p.x <= box.x + box.width))
    expect(inRank.length).toBeGreaterThan(0)
    for (const p of interior) for (const box of between) expect(inBox(p, box)).toBe(false)

    const { path } = routedPath([
      { x: from.x + from.width, y: from.y + NODE_HEIGHT / 2 },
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

// ADR-0609
describe('the width of a column', () => {
  const AGENTS = ['agent:alpha', 'agent:beta']
  const PRESETS = ['lib/p1.preset.yaml', 'lib/p2.preset.yaml']
  /** `widths` by id; every other node needs 100. */
  const lay = (widths: Record<string, number>, reply = sampleReply()) => layoutGraph(indexGraph(reply), row => widths[row.id] ?? 100)
  const widthsOf = (pos: ReadonlyMap<string, NodeBox>, ids: string[]) => ids.map(id => pos.get(id)!.width)

  it('is what its widest node needs, rounded up, for that column alone', () => {
    const { positions } = lay({ 'agent:beta': 130.2, 'lib/p1.preset.yaml': 170, 'lib/p2.preset.yaml': 110 })
    expect(widthsOf(positions, AGENTS)).toEqual([131, 131])
    expect(widthsOf(positions, PRESETS)).toEqual([170, 170])
    expect(widthsOf(positions, ['lib/skills/s1'])).toEqual([100])
  })

  it('is never under 96 or over 240', () => {
    const { positions } = lay({ 'agent:alpha': 20, 'agent:beta': 30, 'lib/p1.preset.yaml': 900 })
    expect([MIN_NODE_WIDTH, MAX_NODE_WIDTH]).toEqual([96, 240])
    expect(widthsOf(positions, AGENTS)).toEqual([96, 96])
    expect(widthsOf(positions, PRESETS)).toEqual([240, 240])
  })

  it('keeps the left edges of a column in line, and 80 px between two columns', () => {
    const { positions } = lay({ 'agent:alpha': 200, 'lib/p2.preset.yaml': 140, 'lib/nested.preset.yaml': 180, 'lib/hooks/h1': 120 })
    const columns = new Map<number, Set<number>>()
    for (const [id, box] of positions) {
      if (id === 'lib/old.md') continue
      columns.set(box.x, (columns.get(box.x) ?? new Set()).add(box.width))
    }
    const inOrder = [...columns].sort(([a], [b]) => a - b)
    expect(inOrder.map(([, widths]) => widths.size), 'one width at each left edge').toEqual([1, 1, 1, 1])
    for (let i = 1; i < inOrder.length; i++) {
      const [x, widths] = inOrder[i - 1]
      expect(inOrder[i][0] - (x + [...widths][0])).toBeCloseTo(80)
    }
  })

  it('moves the columns right of it and nothing up or down', () => {
    const narrow = lay({}).positions
    const wide = lay({ 'agent:alpha': 200 }).positions
    for (const [id, box] of narrow) {
      const isAgent = AGENTS.includes(id)
      expect(wide.get(id), id).toEqual({ x: box.x + (isAgent ? 0 : 100), y: box.y, width: isAgent ? 200 : 100 })
    }
  })

  it('counts each column of the block of unused items by itself, 20 px apart, from the left edge of the item column', () => {
    const reply = sampleReply()
    reply.nodes = reply.nodes.filter(n => n.id !== 'lib/old.md')
    // Four in two columns, by name: a c | b d.
    for (const n of ['a', 'b', 'c', 'd']) reply.nodes.push(node(`lib/${n}.md`, 'Instruction', { used: null }))
    const { positions } = lay({ 'lib/c.md': 150, 'lib/b.md': 300, 'lib/hooks/h1': 130, 'lib/skills/s1': 180 }, reply)
    const block = (id: string) => positions.get(`lib/${id}.md`)!
    const left = positions.get('lib/skills/s1')!.x
    expect(['a', 'c'].map(id => [block(id).x, block(id).width])).toEqual([[left, 150], [left, 150]])
    expect(['b', 'd'].map(id => [block(id).x, block(id).width])).toEqual([[left + 170, 240], [left + 170, 240]])
    expect([block('a').y, block('c').y]).toEqual([block('b').y, block('d').y])
    expect(block('c').y - block('a').y).toBe(NODE_HEIGHT + 14)
  })

  it('sameWidths sees one node with another width', () => {
    const { positions } = lay({})
    expect(sameWidths(positions, lay({}).positions)).toBe(true)
    expect(sameWidths(positions, lay({ 'lib/old.md': 120 }).positions)).toBe(false)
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
    const { positions, routes } = layoutGraph(g, byName)
    const back = g.edges.find(e => e.row.from === 'lib/b.yaml')!
    const route = routes.get(back.id)!
    const from = positions.get('lib/b.yaml')!
    const to = positions.get('lib/a.yaml')!
    expect(route[route.length - 1].x, 'dagre routes it right to left').toBeLessThan(route[0].x)
    const sourceHandle = { x: from.x + from.width, y: from.y + NODE_HEIGHT / 2 }
    const targetHandle = { x: to.x, y: to.y + NODE_HEIGHT / 2 }
    const strictlyInside = (p: XY, box: NodeBox) =>
      p.x > box.x + 1 && p.x < box.x + box.width - 1 && p.y > box.y + 1 && p.y < box.y + NODE_HEIGHT - 1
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
