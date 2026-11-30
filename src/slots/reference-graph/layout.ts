// Node coordinates for the reference graph: dagre left to right (agents → presets → items), then the unused items that
//   refer to nothing and nothing refers to placed in a block below the item column (dagre would stack them in its first rank, among the agents).
// Each edge keeps dagre's route (its points), so an edge that skips a rank is drawn around the nodes in between, not behind them.
// Coordinates are a screen fact (ADR-0427), so they are computed here and never asked of the daemon.

import dagre from '@dagrejs/dagre'

import { isUnused, TOGGLE_KINDS, type GraphIndex } from './graphModel'

/** Every node is drawn at this fixed size (the name is cut with an ellipsis), so the layout needs no measuring. */
export const NODE_WIDTH = 190
export const NODE_HEIGHT = 46

const RANK_SEP = 80
const NODE_SEP = 14
const BLOCK_GAP = 60
const BLOCK_COL_GAP = 20
const BLOCK_ROW_GAP = 14

export interface XY {
  x: number
  y: number
}

/** Top-left corner of each node, by id. */
export type Positions = ReadonlyMap<string, XY>

/** dagre's route of each edge, by edge id: from the source's border, through the gaps between nodes, to the target's border. */
export type Routes = ReadonlyMap<string, readonly XY[]>

export interface Layout {
  positions: Positions
  routes: Routes
}

const KIND_ORDER: readonly string[] = [...TOGGLE_KINDS, 'Missing', 'Unknown']

export function layoutGraph(g: GraphIndex): Layout {
  const block: string[] = []
  const dg = new dagre.graphlib.Graph()
  dg.setGraph({ rankdir: 'LR', ranksep: RANK_SEP, nodesep: NODE_SEP })
  dg.setDefaultEdgeLabel(() => ({}))
  for (const node of g.nodes.values()) {
    const linked = (g.out.get(node.id)?.length ?? 0) + (g.in.get(node.id)?.length ?? 0) > 0
    if (isUnused(node) && !linked) block.push(node.id)
    else dg.setNode(node.id, { width: NODE_WIDTH, height: NODE_HEIGHT })
  }
  for (const e of g.edges) dg.setEdge(e.row.from, e.row.to)
  dagre.layout(dg)

  const routes = new Map<string, XY[]>()
  for (const e of g.edges) {
    routes.set(e.id, (dg.edge(e.row.from, e.row.to).points ?? []).map((p: XY) => ({ x: p.x, y: p.y })))
  }

  const positions = new Map<string, XY>()
  let itemX: number | null = null
  let anyX = 0
  let bottom = 0
  for (const id of dg.nodes()) {
    const n = dg.node(id)
    const pos = { x: n.x - NODE_WIDTH / 2, y: n.y - NODE_HEIGHT / 2 }
    positions.set(id, pos)
    const kind = g.nodes.get(id)?.kind
    if (kind !== 'Agent' && kind !== 'Preset') itemX = Math.max(itemX ?? pos.x, pos.x)
    anyX = Math.max(anyX, pos.x)
    bottom = Math.max(bottom, pos.y + NODE_HEIGHT)
  }

  if (block.length > 0) {
    block.sort((a, b) => {
      const na = g.nodes.get(a)!
      const nb = g.nodes.get(b)!
      return (
        KIND_ORDER.indexOf(na.kind) - KIND_ORDER.indexOf(nb.kind) ||
        na.name.localeCompare(nb.name) ||
        a.localeCompare(b)
      )
    })
    const left = itemX ?? anyX
    const top = positions.size > 0 ? bottom + BLOCK_GAP : 0
    const cols = Math.ceil(Math.sqrt(block.length))
    block.forEach((id, i) => {
      positions.set(id, {
        x: left + (i % cols) * (NODE_WIDTH + BLOCK_COL_GAP),
        y: top + Math.floor(i / cols) * (NODE_HEIGHT + BLOCK_ROW_GAP),
      })
    })
  }
  return { positions, routes }
}

/** Positions a fraction `t` (0..1) of the way from `from` to `to`; a node with no `from` position is already at its target. */
export function lerpPositions(from: Positions, to: Positions, t: number): Map<string, XY> {
  const out = new Map<string, XY>()
  for (const [id, end] of to) {
    const start = from.get(id) ?? end
    out.set(id, { x: start.x + (end.x - start.x) * t, y: start.y + (end.y - start.y) * t })
  }
  return out
}

/**
 * Routes a fraction `t` (0..1) of the way from `from` to `to`, point by point. A route with another point count (the edge now
 * spans other ranks) is first resampled to the target's count; an edge with no `from` route is already at its target.
 */
export function lerpRoutes(from: Routes, to: Routes, t: number): Map<string, XY[]> {
  const out = new Map<string, XY[]>()
  for (const [id, end] of to) {
    const old = from.get(id)
    const start = old === undefined ? end : old.length === end.length ? old : resample(old, end.length)
    out.set(
      id,
      end.map((p, i) => ({ x: start[i].x + (p.x - start[i].x) * t, y: start[i].y + (p.y - start[i].y) * t })),
    )
  }
  return out
}

/** `n` (2 or more) points spread evenly by length along the polyline `points` (2 or more), its two ends kept. */
function resample(points: readonly XY[], n: number): XY[] {
  const cum = [0]
  for (let i = 1; i < points.length; i++) {
    cum.push(cum[i - 1] + Math.hypot(points[i].x - points[i - 1].x, points[i].y - points[i - 1].y))
  }
  const total = cum[cum.length - 1]
  const out: XY[] = []
  let seg = 1
  for (let k = 0; k < n; k++) {
    const at = (total * k) / (n - 1)
    while (seg < points.length - 1 && cum[seg] < at) seg++
    const a = points[seg - 1]
    const b = points[seg]
    const len = cum[seg] - cum[seg - 1]
    const f = len === 0 ? 0 : (at - cum[seg - 1]) / len
    out.push({ x: a.x + (b.x - a.x) * f, y: a.y + (b.y - a.y) * f })
  }
  return out
}
