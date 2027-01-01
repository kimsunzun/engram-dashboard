// Where the viewport goes when the nodes get a new layout (another node or edge set, other column widths) — so the part the user was looking at stays put.
// Another node or edge set, in order (`planViewport`): focus mode fits the new chain; a search fits the new matches; a fitted view fits again; otherwise the
//   anchor node (the clicked one, else the one nearest the view centre) keeps its screen position and the zoom stays (`keepViewport`). An anchor that is gone
//   hands over to its nearest surviving neighbour (by graph distance, then by old position).
// Only other column widths: a view that is still a fit fits the same nodes again, any other keeps its anchor, in focus mode and in a search too.

import { getViewportForBounds, type Viewport } from '@xyflow/react'

import { chain, matchingIds, type GraphIndex } from './graphModel'
import { NODE_HEIGHT, type NodeBox, type Positions, type XY } from './layout'
import type { ShowMove } from './viewState'

export const MIN_ZOOM = 0.1
export const MAX_ZOOM = 2
/** A fit never zooms in past this, so fitting one or two nodes does not blow them up. */
export const MAX_FIT_ZOOM = 1.25
/** Margin around a fit, per side. A bare number is pixels to `getViewportForBounds` (it floors it), so 0.12 would be no margin. */
const FIT_PADDING = '12%'

export interface Size {
  width: number
  height: number
}

/**
 * The minimap's box. The slot draws it at this size in React Flow's bottom-right panel (`MiniMap` in `ReferenceGraphSlot.tsx`),
 * which sits `PANEL_MARGIN` in from the canvas edges (`.react-flow__panel { margin: 15px }` in `@xyflow/react`'s base.css) — a
 * fit keeps that corner clear, so change the three together.
 */
export const MINIMAP_SIZE: Size = { width: 120, height: 80 }
const PANEL_MARGIN = 15
/** How far a reserving fit's drawn nodes may pass its area and still count as held — floating-point error only. */
const HOLD_SLACK_PX = 0.001
const MINIMAP_CORNER: Size = { width: MINIMAP_SIZE.width + PANEL_MARGIN, height: MINIMAP_SIZE.height + PANEL_MARGIN }

interface Bounds {
  x: number
  y: number
  width: number
  height: number
}

/** Whether `bounds` drawn at `vp` reach into the minimap's corner of a canvas of `size`. */
function reachesMinimap(bounds: Bounds, vp: Viewport, size: Size): boolean {
  const right = (bounds.x + bounds.width) * vp.zoom + vp.x
  const bottom = (bounds.y + bounds.height) * vp.zoom + vp.y
  return right > size.width - MINIMAP_CORNER.width && bottom > size.height - MINIMAP_CORNER.height
}

/**
 * The viewport that fits `ids` (those with a position); null when none has one. When the plain fit would put nodes under the
 * minimap, they are fitted beside it or above it instead — whichever draws them larger. A reserving fit that cannot hold the nodes
 * (the zoom floor reached) does not count: the plain fit is kept, as clipping is no better than a covered corner.
 */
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
    maxX = Math.max(maxX, p.x + p.width)
    maxY = Math.max(maxY, p.y + NODE_HEIGHT)
  }
  if (minX === Infinity) return null
  const bounds: Bounds = { x: minX, y: minY, width: maxX - minX, height: maxY - minY }
  const fitIn = (area: Size) => getViewportForBounds(bounds, area.width, area.height, MIN_ZOOM, MAX_FIT_ZOOM, FIT_PADDING)
  const whole = fitIn(size)
  if (!reachesMinimap(bounds, whole, size)) return whole
  const beside = { width: size.width - MINIMAP_CORNER.width, height: size.height }
  const above = { width: size.width, height: size.height - MINIMAP_CORNER.height }
  // A fit that exactly holds the nodes can compute a hair past its area (e.g. 411.00000000000006 of 411).
  const holds = (area: Size, vp: Viewport) =>
    bounds.width * vp.zoom <= area.width + HOLD_SLACK_PX && bounds.height * vp.zoom <= area.height + HOLD_SLACK_PX
  const clear = [beside, above]
    .filter(area => area.width > 0 && area.height > 0)
    .map(area => ({ area, vp: fitIn(area) }))
    .filter(({ area, vp }) => holds(area, vp))
    .map(({ vp }) => vp)
  if (clear.length === 0) return whole
  return clear.reduce((best, vp) => (vp.zoom > best.zoom ? vp : best))
}

/** Equal up to float noise of an animated move (half a pixel, a thousandth of zoom); null equals nothing. */
export function sameViewport(a: Viewport, b: Viewport | null): boolean {
  return b !== null && Math.abs(a.x - b.x) < 0.5 && Math.abs(a.y - b.y) < 0.5 && Math.abs(a.zoom - b.zoom) < 1e-3
}

function centre(p: NodeBox): XY {
  return { x: p.x + p.width / 2, y: p.y + NODE_HEIGHT / 2 }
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

export interface KeepInput {
  /** The clicked node before the update. */
  selected: string | null
  oldGraph: GraphIndex
  newGraph: GraphIndex
  oldPositions: Positions
  newPositions: Positions
  /** Nodes visible before the update. */
  oldVisible: ReadonlySet<string>
  /** Where the canvas stands over `oldPositions`. */
  viewport: Viewport
  size: Size
}

export interface PlanInput extends KeepInput {
  /** Focus after the update (already handed over by `survivor`). */
  focus: string | null
  query: string
  fitted: boolean
  /** Nodes visible after the update. */
  newVisible: ReadonlySet<string>
}

/**
 * What a fit with nothing more specific frames (the first layout, a fit that waited for the canvas to get a size): the visible
 * search matches while a search has any — the same rule as an update during a search — else every visible node.
 */
export function fitTargetIds(g: GraphIndex, query: string, visible: ReadonlySet<string>): string[] {
  const matches = [...matchingIds(g, query)].filter(id => visible.has(id))
  return matches.length > 0 ? matches : [...visible]
}

/** Where the view goes after an update with another node or edge set; null = leave it. */
export function planViewport(p: PlanInput): ShowMove {
  if (p.focus !== null && p.newGraph.nodes.has(p.focus)) {
    return { kind: 'fit', ids: new Set([...chain(p.newGraph, p.focus)].filter(id => p.newVisible.has(id))) }
  }
  if (p.query.trim() !== '') {
    const ids = new Set([...matchingIds(p.newGraph, p.query)].filter(id => p.newVisible.has(id)))
    if (ids.size > 0) return { kind: 'fit', ids }
  }
  if (p.fitted) return { kind: 'fit', ids: new Set(p.newVisible) }
  const viewport = keepViewport(p)
  return viewport === null ? null : { kind: 'viewport', viewport }
}

/** The viewport in which the anchor node stands where it stood on the screen, at the same zoom; null = there is none. */
export function keepViewport(p: KeepInput): Viewport | null {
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
