import { describe, expect, it } from 'vitest'

import { getViewportForBounds } from '@xyflow/react'

import { fitTargetIds, fitViewport, MINIMAP_SIZE, nearestToCentre, planViewport, sameViewport, survivor, type PlanInput } from './anchor'
import { chain, indexGraph, matchingIds, type GraphIndex } from './graphModel'
import { layoutGraph, NODE_HEIGHT, type Positions, type XY } from './layout'
import { edge, node, sampleReply } from './testing/graphFixtures'

const SIZE = { width: 1000, height: 500 }
/** The width of every node in the tests that do not turn on it. */
const WIDTH = 190
const layOut = (g: GraphIndex) => layoutGraph(g, () => WIDTH)
const boxes = (entries: Iterable<readonly [string, XY]>): Positions => new Map([...entries].map(([id, p]) => [id, { ...p, width: WIDTH }]))

function base(oldG: GraphIndex, newG: GraphIndex, over: Partial<PlanInput> = {}): PlanInput {
  const oldPositions = layOut(oldG).positions
  const newPositions = layOut(newG).positions
  return {
    focus: null,
    query: '',
    fitted: false,
    selected: null,
    oldGraph: oldG,
    newGraph: newG,
    oldPositions,
    newPositions,
    oldVisible: new Set(oldG.nodes.keys()),
    newVisible: new Set(newG.nodes.keys()),
    viewport: { x: 10, y: 20, zoom: 2 },
    size: SIZE,
    ...over,
  }
}

/** The viewport `planViewport` leads to. */
function planned(input: PlanInput) {
  const move = planViewport(input)
  return move?.kind === 'fit' ? fitViewport(move.ids, input.newPositions, input.size) : (move?.viewport ?? null)
}

function screen(p: XY, vp: { x: number; y: number; zoom: number }): XY {
  return { x: p.x * vp.zoom + vp.x, y: p.y * vp.zoom + vp.y }
}

const oldG = indexGraph(sampleReply())
const grown = indexGraph({
  ...sampleReply(),
  nodes: [...sampleReply().nodes, node('lib/new.md', 'Instruction')],
  edges: [...sampleReply().edges, edge('lib/p2.preset.yaml', 'lib/new.md')],
})

describe('planViewport', () => {
  it('fitted state → fits the whole new graph', () => {
    const input = base(oldG, grown, { fitted: true })
    expect(planned(input)).toEqual(fitViewport(input.newVisible, input.newPositions, SIZE))
  })

  it('clicked node keeps its screen position and the zoom stays', () => {
    const input = base(oldG, grown, { selected: 'lib/hooks/h1' })
    // The re-layout moved it, so keeping its screen position takes a viewport change.
    expect(input.newPositions.get('lib/hooks/h1')).not.toEqual(input.oldPositions.get('lib/hooks/h1'))
    const vp = planned(input)!
    expect(vp.zoom).toBe(2)
    expect(screen(input.newPositions.get('lib/hooks/h1')!, vp)).toEqual(
      screen(input.oldPositions.get('lib/hooks/h1')!, input.viewport),
    )
  })

  it('no click → the node nearest the view centre is the anchor', () => {
    const input = base(oldG, grown)
    const anchor = nearestToCentre(input.oldVisible, input.oldPositions, input.viewport, SIZE)!
    expect(input.newPositions.get(anchor)).not.toEqual(input.oldPositions.get(anchor))
    const vp = planned(input)!
    expect(screen(input.newPositions.get(anchor)!, vp)).toEqual(screen(input.oldPositions.get(anchor)!, input.viewport))
  })

  it('focus mode → fits the new chain', () => {
    const input = base(oldG, grown, { focus: 'lib/p2.preset.yaml', fitted: true })
    const ids = chain(grown, 'lib/p2.preset.yaml')
    expect(ids.has('lib/new.md')).toBe(true)
    expect(planned(input)).toEqual(fitViewport(ids, input.newPositions, SIZE))
  })

  it('searching → fits the new matches', () => {
    const input = base(oldG, grown, { query: 'NEW', fitted: true })
    expect(planned(input)).toEqual(fitViewport(matchingIds(grown, 'new'), input.newPositions, SIZE))
  })

  it('a search with no match falls back to the next rule', () => {
    const input = base(oldG, grown, { query: 'zzz', fitted: true })
    expect(planned(input)).toEqual(fitViewport(input.newVisible, input.newPositions, SIZE))
  })

  it('anchor gone → its surviving neighbour keeps its screen position', () => {
    const shrunk = indexGraph({
      nodes: sampleReply().nodes.filter(n => n.id !== 'lib/nested.preset.yaml'),
      edges: sampleReply().edges.filter(e => e.from !== 'lib/nested.preset.yaml' && e.to !== 'lib/nested.preset.yaml'),
    })
    const input = base(oldG, shrunk, { selected: 'lib/nested.preset.yaml' })
    const kept = survivor('lib/nested.preset.yaml', oldG, shrunk, input.oldPositions)!
    expect(['lib/p1.preset.yaml', 'lib/skills/s1']).toContain(kept)
    const vp = planned(input)!
    expect(screen(input.newPositions.get(kept)!, vp)).toEqual(screen(input.oldPositions.get(kept)!, input.viewport))
  })
})

describe('survivor', () => {
  // gone — a (gone) — far, and gone — b (gone) — c (gone) — near; far is two edges away, near three.
  const old = indexGraph({
    nodes: ['gone', 'a', 'b', 'c', 'far', 'near', 'island'].map(id => node(id, 'Preset')),
    edges: [edge('gone', 'a'), edge('a', 'far'), edge('gone', 'b'), edge('b', 'c'), edge('c', 'near')],
  })
  const pos = boxes([
    ['gone', { x: 0, y: 0 }],
    ['a', { x: 0, y: 100 }],
    ['b', { x: 0, y: -100 }],
    ['c', { x: 0, y: -50 }],
    ['far', { x: 5000, y: 5000 }],
    ['near', { x: 10, y: 0 }],
    ['island', { x: 20, y: 0 }],
  ])

  it('is the node itself when it survives', () => {
    expect(survivor('far', old, old, pos)).toBe('far')
  })

  it('prefers graph distance over position', () => {
    const next = indexGraph({ nodes: ['far', 'near', 'island'].map(id => node(id, 'Preset')), edges: [] })
    expect(survivor('gone', old, next, pos)).toBe('far')
  })

  it('breaks a graph-distance tie by old position', () => {
    const tie = indexGraph({
      nodes: ['gone', 'x', 'y'].map(id => node(id, 'Preset')),
      edges: [edge('x', 'gone'), edge('gone', 'y')],
    })
    const tiePos = boxes([
      ['gone', { x: 0, y: 0 }],
      ['x', { x: 300, y: 0 }],
      ['y', { x: 0, y: 40 }],
    ])
    const next = indexGraph({ nodes: ['x', 'y'].map(id => node(id, 'Preset')), edges: [] })
    expect(survivor('gone', tie, next, tiePos)).toBe('y')
  })

  it('with no surviving neighbour falls back to the nearest surviving node by old position', () => {
    // island has no edge: the nearest surviving node by old position wins, not a graph neighbour.
    const next = indexGraph({ nodes: ['near', 'far'].map(id => node(id, 'Preset')), edges: [] })
    expect(survivor('island', old, next, pos)).toBe('near')
    const lonely = indexGraph({ nodes: [node('solo', 'Preset'), node('island', 'Preset')], edges: [] })
    expect(survivor('solo', lonely, indexGraph({ nodes: [node('island', 'Preset')], edges: [] }), pos)).toBe('island')
  })

  it('is null when nothing survives', () => {
    expect(survivor('gone', old, indexGraph({ nodes: [], edges: [] }), pos)).toBeNull()
  })
})

describe('fitTargetIds — the first layout with a query typed while loading', () => {
  const all = new Set(oldG.nodes.keys())
  it('frames the visible matches when the query has any', () => {
    expect(fitTargetIds(oldG, 'P1', all)).toEqual(['lib/p1.preset.yaml'])
    const vp = fitViewport(fitTargetIds(oldG, 'P1', all), layOut(oldG).positions, SIZE)
    expect(vp).not.toEqual(fitViewport(all, layOut(oldG).positions, SIZE))
  })
  it('frames everything visible with no query, no match, or only hidden matches', () => {
    expect(new Set(fitTargetIds(oldG, '', all))).toEqual(all)
    expect(new Set(fitTargetIds(oldG, 'zzz', all))).toEqual(all)
    const noOld = new Set([...all].filter(id => id !== 'lib/old.md'))
    expect(new Set(fitTargetIds(oldG, 'old', noOld))).toEqual(noOld)
  })
})

// ADR-0609
describe('nearestToCentre', () => {
  it('measures to the middle of a node as wide as it is', () => {
    // The view's centre is (100, 23): the middle of a node of 200 px at 0, and 2 px from that of a narrow one at 50.
    const view = { x: SIZE.width / 2 - 100, y: SIZE.height / 2 - NODE_HEIGHT / 2, zoom: 1 }
    const at = (width: number): Positions => new Map([['a', { x: 0, y: 0, width }], ['b', { x: 50, y: 0, width: 96 }]])
    expect(nearestToCentre(['a', 'b'], at(200), view, SIZE)).toBe('a')
    expect(nearestToCentre(['a', 'b'], at(96), view, SIZE)).toBe('b')
  })
})

describe('sameViewport', () => {
  it('ignores float noise, sees a real move, and nothing equals null', () => {
    const a = { x: 10, y: 20, zoom: 1 }
    expect(sameViewport({ x: 10.2, y: 19.9, zoom: 1.0004 }, a)).toBe(true)
    expect(sameViewport({ x: 14, y: 20, zoom: 1 }, a)).toBe(false)
    expect(sameViewport({ x: 10, y: 20, zoom: 1.1 }, a)).toBe(false)
    expect(sameViewport(a, null)).toBe(false)
  })
})

describe('fitViewport', () => {
  it('caps the zoom when fitting a single node', () => {
    const vp = fitViewport(['a'], boxes([['a', { x: 0, y: 0 }]]), SIZE)!
    expect(vp.zoom).toBeLessThanOrEqual(1.25)
  })
  it('is null for ids without positions', () => {
    expect(fitViewport(['nope'], new Map(), SIZE)).toBeNull()
  })

  it('a fit keeps a 12% margin between the nodes and the canvas edges', () => {
    const wide = boxes([
      ['a', { x: 0, y: 0 }],
      ['b', { x: 2000, y: 0 }],
    ])
    const w = fitViewport(wide.keys(), wide, SIZE)!
    const marginX = Math.floor(SIZE.width * 0.12)
    expect(w.x).toBeGreaterThanOrEqual(marginX - 1)
    expect((2000 + WIDTH) * w.zoom + w.x).toBeLessThanOrEqual(SIZE.width - marginX + 1)
    const tall = boxes([
      ['a', { x: 0, y: 0 }],
      ['b', { x: 0, y: 1000 }],
    ])
    const t = fitViewport(tall.keys(), tall, SIZE)!
    const marginY = Math.floor(SIZE.height * 0.12)
    expect(t.y).toBeGreaterThanOrEqual(marginY - 1)
    expect((1000 + NODE_HEIGHT) * t.zoom + t.y).toBeLessThanOrEqual(SIZE.height - marginY + 1)
  })

  // The minimap sits 15 px in from the bottom-right corner (React Flow's panel margin), MINIMAP_SIZE large.
  const underMinimap = (vp: { x: number; y: number; zoom: number }, right: number, bottom: number) =>
    right * vp.zoom + vp.x > SIZE.width - MINIMAP_SIZE.width - 15 && bottom * vp.zoom + vp.y > SIZE.height - MINIMAP_SIZE.height - 15

  it('a fit that would reach under the minimap fits beside or above it instead (A9)', () => {
    const positions = boxes([
      ['a', { x: 0, y: 0 }],
      ['b', { x: 2000, y: 1000 }],
    ])
    const right = 2000 + WIDTH
    const bottom = 1000 + NODE_HEIGHT
    const plain = getViewportForBounds({ x: 0, y: 0, width: right, height: bottom }, SIZE.width, SIZE.height, 0.1, 1.25, '12%')
    expect(underMinimap(plain, right, bottom)).toBe(true)
    const vp = fitViewport(['a', 'b'], positions, SIZE)!
    expect(underMinimap(vp, right, bottom)).toBe(false)
    expect(vp.zoom).toBeLessThan(plain.zoom)
  })

  it('when neither reserving fit can hold the nodes (zoom floor), the plain fit is kept — no clipped side fit (A9 FIX 1)', () => {
    // About a hundred unlinked items in a small canvas: the plain fit clamps to the 0.1 zoom floor (inside the margin it would be
    //   about 0.077) and both reserving fits hit the floor too, where they cannot hold the nodes.
    const small = { width: 220, height: 150 }
    const positions = boxes(Array.from({ length: 100 }, (_, i) => [`n${i}`, { x: (i % 10) * 220, y: Math.floor(i / 10) * 70 }] as const))
    const right = 9 * 220 + WIDTH
    const bottom = 9 * 70 + NODE_HEIGHT
    const plain = getViewportForBounds({ x: 0, y: 0, width: right, height: bottom }, small.width, small.height, 0.1, 1.25, '12%')
    expect(plain.zoom).toBeCloseTo(0.1)
    expect(fitViewport(positions.keys(), positions, small)).toEqual(plain)
  })

  it('a reserving fit at the zoom floor that holds the nodes exactly is kept despite float noise (401×51 nodes, 175.1×100 — A9 FIX round 3)', () => {
    // With the fit's margin a reserving fit fills its area only at the 0.1 zoom floor: beside the minimap is 40.1 px wide and the
    //   401 px of nodes draw 40.1 px there, which computes a hair past.
    const size = { width: 175.1, height: 100 }
    const positions = boxes([
      ['a', { x: 0, y: 0 }],
      ['b', { x: 401 - WIDTH, y: 51 - NODE_HEIGHT }],
    ])
    const right = 401
    const bottom = 51
    // How far the drawn nodes reach into the minimap's box (the smaller of the two overlaps; 0 = clear).
    const intrusion = (vp: { x: number; y: number; zoom: number }) =>
      Math.max(
        0,
        Math.min(right * vp.zoom + vp.x - (size.width - MINIMAP_SIZE.width - 15), bottom * vp.zoom + vp.y - (size.height - MINIMAP_SIZE.height - 15)),
      )
    const plain = getViewportForBounds({ x: 0, y: 0, width: right, height: bottom }, size.width, size.height, 0.1, 1.25, '12%')
    expect(intrusion(plain)).toBeGreaterThan(50)
    const vp = fitViewport(positions.keys(), positions, size)!
    expect(vp).not.toEqual(plain)
    expect(vp.zoom).toBe(0.1)
    // getViewportForBounds places the bounds 1 px in from the area's edge, so a fit that fills its area ends 1 px past it.
    expect(intrusion(vp)).toBeLessThanOrEqual(1)
  })

  it('a reserving fit short of its area by more than float error is not held: the plain fit stays (100 unused items, 330×153.25 — A9 FIX round 4)', () => {
    // The unused block's layout of 100 items (layout.ts): ten columns 210 apart, ten rows 60 apart — 2080 × 586.
    const size = { width: 330, height: 153.25 }
    const positions = boxes(Array.from({ length: 100 }, (_, i) => [`n${i}`, { x: (i % 10) * 210, y: Math.floor(i / 10) * 60 }] as const))
    const right = 9 * 210 + WIDTH
    const bottom = 9 * 60 + NODE_HEIGHT
    // Above the minimap: 58.25 px high, the nodes 58.6 px at the 0.1 floor — 0.35 px short, which must not count as held. Beside it:
    //   195 px wide, the nodes 208 px at the floor.
    const plain = getViewportForBounds({ x: 0, y: 0, width: right, height: bottom }, size.width, size.height, 0.1, 1.25, '12%')
    expect(plain.zoom).toBeGreaterThan(0.12)
    expect(fitViewport(positions.keys(), positions, size)).toEqual(plain)
  })

  // ADR-0609
  it('counts the width of each node: the one that reaches furthest right need not be the last', () => {
    const positions: Positions = new Map([
      ['wide', { x: 0, y: 0, width: 240 }],
      ['narrow', { x: 100, y: 60, width: 96 }],
    ])
    const fit = (width: number) => getViewportForBounds({ x: 0, y: 0, width, height: 60 + NODE_HEIGHT }, SIZE.width, SIZE.height, 0.1, 1.25, '12%')
    expect(fitViewport(positions.keys(), positions, SIZE)).toEqual(fit(240))
    expect(fit(240)).not.toEqual(fit(196))
  })

  it('a fit clear of the minimap is the plain fit', () => {
    const vp = fitViewport(['a'], boxes([['a', { x: 0, y: 0 }]]), SIZE)!
    expect(vp).toEqual(getViewportForBounds({ x: 0, y: 0, width: WIDTH, height: NODE_HEIGHT }, SIZE.width, SIZE.height, 0.1, 1.25, '12%'))
  })
})
