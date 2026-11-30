// Where the viewport goes when a new graph changes the node or edge set — so the part the user was looking at stays put.
// Order: focus mode fits the new chain; a search fits the new matches; a fitted view fits again; otherwise the anchor node
//   (the clicked one, else the one nearest the view centre) keeps its screen position and the zoom stays. An anchor that is gone
//   hands over to its nearest surviving neighbour (by graph distance, then by old position).

import { getViewportForBounds, type Viewport } from '@xyflow/react'

import { chain, matchingIds, type GraphIndex } from './graphModel'
import { NODE_HEIGHT, NODE_WIDTH, type Positions, type XY } from './layout'

export const MIN_ZOOM = 0.1
export const MAX_ZOOM = 2
/** A fit never zooms in past this, so fitting one or two nodes does not blow them up. */
export const MAX_FIT_ZOOM = 1.25
const FIT_PADDING = 0.12

export interface Size {
  width: number
  height: number
}

/** The viewport that fits `ids` (those with a position); null when none has one. */
export function fitViewport(ids: Iterable<string>, positions: Positions, size: Size): Viewport | null {
  let minX = Infinity
  let minY = Infinity
  let maxX = -Infinity
  let maxY = -Infinity
  for (const id of ids) {
    const p = positions.get(id)
    if (!p) continue
    minX = Math.min(minX, p.x)
    minY = Math.min(minY, p.y)
    maxX = Math.max(maxX, p.x + NODE_WIDTH)
    maxY = Math.max(maxY, p.y + NODE_HEIGHT)
  }
  if (minX === Infinity) return null
  return getViewportForBounds(
    { x: minX, y: minY, width: maxX - minX, height: maxY - minY },
    size.width,
    size.height,
    MIN_ZOOM,
    MAX_FIT_ZOOM,
    FIT_PADDING,
  )
}

/** Equal up to float noise of an animated move (half a pixel, a thousandth of zoom); null equals nothing. */
export function sameViewport(a: Viewport, b: Viewport | null): boolean {
  return b !== null && Math.abs(a.x - b.x) < 0.5 && Math.abs(a.y - b.y) < 0.5 && Math.abs(a.zoom - b.zoom) < 1e-3
}

function centre(p: XY): XY {
  return { x: p.x + NODE_WIDTH / 2, y: p.y + NODE_HEIGHT / 2 }
}

function distance(a: XY, b: XY): number {
  return Math.hypot(a.x - b.x, a.y - b.y)
}

/** Of `candidates`, the one whose position is nearest `to` (ties: smaller id). */
function nearest(candidates: Iterable<string>, positions: Positions, to: XY): string | null {
  let best: string | null = null
  let bestD = Infinity
  for (const id of candidates) {
    const p = positions.get(id)
    if (!p) continue
    const d = distance(centre(p), to)
    if (d < bestD || (d === bestD && best !== null && id < best)) {
      best = id
      bestD = d
    }
  }
  return best
}

/** The visible node nearest the centre of the view. */
export function nearestToCentre(ids: Iterable<string>, positions: Positions, viewport: Viewport, size: Size): string | null {
  const c = { x: (size.width / 2 - viewport.x) / viewport.zoom, y: (size.height / 2 - viewport.y) / viewport.zoom }
  return nearest(ids, positions, c)
}

/**
 * `id` itself when the new graph still has it; else the surviving node fewest edges away in the old graph (either
 * direction), ties broken by old position; else the surviving node nearest by old position; null when nothing survives.
 */
export function survivor(id: string, oldG: GraphIndex, newG: GraphIndex, oldPositions: Positions): string | null {
  if (newG.nodes.has(id)) return id
  const origin = oldPositions.get(id)
  const at = origin ? centre(origin) : { x: 0, y: 0 }
  const seen = new Set([id])
  let layer = [id]
  while (layer.length > 0) {
    const next: string[] = []
    const visit = (n: string) => {
      if (seen.has(n)) return
      seen.add(n)
      next.push(n)
    }
    for (const cur of layer) {
      for (const e of oldG.out.get(cur) ?? []) visit(e.row.to)
      for (const e of oldG.in.get(cur) ?? []) visit(e.row.from)
    }
    const alive = next.filter(n => newG.nodes.has(n))
    if (alive.length > 0) return nearest(alive, oldPositions, at)
    layer = next
  }
  return nearest(
    [...newG.nodes.keys()].filter(n => oldPositions.has(n)),
    oldPositions,
    at,
  )
}

export interface PlanInput {
  /** Focus after the update (already handed over by `survivor`). */
  focus: string | null
  query: string
  fitted: boolean
  /** The clicked node before the update. */
  selected: string | null
  oldGraph: GraphIndex
  newGraph: GraphIndex
  oldPositions: Positions
  newPositions: Positions
  /** Nodes visible before / after the update. */
  oldVisible: ReadonlySet<string>
  newVisible: ReadonlySet<string>
  viewport: Viewport
  size: Size
}

/**
 * What a fit with nothing more specific frames (the first layout, a fit that waited for the canvas to get a size): the visible
 * search matches while a search has any — the same rule as an update during a search — else every visible node.
 */
export function fitTargetIds(g: GraphIndex, query: string, visible: ReadonlySet<string>): string[] {
  const matches = [...matchingIds(g, query)].filter(id => visible.has(id))
  return matches.length > 0 ? matches : [...visible]
}

/** The viewport after a structural update; null = leave it. */
export function planViewport(p: PlanInput): Viewport | null {
  if (p.focus !== null && p.newGraph.nodes.has(p.focus)) {
    const ids = [...chain(p.newGraph, p.focus)].filter(id => p.newVisible.has(id))
    return fitViewport(ids, p.newPositions, p.size)
  }
  if (p.query.trim() !== '') {
    const ids = [...matchingIds(p.newGraph, p.query)].filter(id => p.newVisible.has(id))
    if (ids.length > 0) return fitViewport(ids, p.newPositions, p.size)
  }
  if (p.fitted) return fitViewport(p.newVisible, p.newPositions, p.size)
  const anchor =
    p.selected !== null && p.oldPositions.has(p.selected)
      ? p.selected
      : nearestToCentre(p.oldVisible, p.oldPositions, p.viewport, p.size)
  if (anchor === null) return null
  const kept = survivor(anchor, p.oldGraph, p.newGraph, p.oldPositions)
  if (kept === null) return null
  const before = p.oldPositions.get(kept)
  const after = p.newPositions.get(kept)
  if (!before || !after) return null
  const { zoom } = p.viewport
  return { zoom, x: p.viewport.x + (before.x - after.x) * zoom, y: p.viewport.y + (before.y - after.y) * zoom }
}
