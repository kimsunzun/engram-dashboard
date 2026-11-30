// One edge of the reference graph, drawn along dagre's route (layout.ts): a B-spline from the source handle to the target handle
//   with the route's interior points as control points, so an edge that skips a rank goes around the nodes in between instead of
//   behind them — as mermaid draws dagre's edges. A backward edge (a preset cycle) uses dagre's own ends instead (`edgePoints`). Stroke, marker, label and class come from the edge object as for a built-in edge.

import { memo } from 'react'
import { BaseEdge, type Edge, type EdgeProps } from '@xyflow/react'

import type { XY } from './layout'

export interface RoutedEdgeData extends Record<string, unknown> {
  /** dagre's whole route, its two ends on the node borders ([`edgePoints`] decides whether those ends or the handles are used). */
  route: readonly XY[]
}

export type RoutedFlowEdge = Edge<RoutedEdgeData, 'routed'>

type Cubic = [XY, XY, XY, XY]

/** Points sampled on each cubic to find the label point; the label only has to look centred. */
const LABEL_SAMPLES = 16

/**
 * The uniform cubic B-spline of d3-shape's `curveBasis` (mermaid's default flowchart curve for dagre's routes) over `points`, the
 * source handle first and the target handle last. The points are control points: the curve passes near the interior ones, not
 * through them, and stays inside their hull, so a route whose x only grows never turns back or overshoots. As in d3, the end points
 * count twice and a straight piece joins each handle to where the spline starts and ends, so the edge sits exactly on its handles.
 * The label point is on the curve, halfway along its length.
 */
export function routedPath(points: readonly XY[]): { path: string; labelX: number; labelY: number } {
  const first = points[0]
  const last = points[points.length - 1]
  const q = [first, ...points, last]
  const segments: Cubic[] = []
  for (let i = 0; i + 3 < q.length; i++) {
    const [a, b, c, d] = q.slice(i, i + 4)
    segments.push([
      weighted([a, 1], [b, 4], [c, 1]),
      weighted([b, 2], [c, 1]),
      weighted([b, 1], [c, 2]),
      weighted([b, 1], [c, 4], [d, 1]),
    ])
  }
  const path =
    `M ${first.x},${first.y} L ${segments[0][0].x},${segments[0][0].y}` +
    segments.map(([, c1, c2, b]) => ` C ${c1.x},${c1.y} ${c2.x},${c2.y} ${b.x},${b.y}`).join('') +
    ` L ${last.x},${last.y}`

  const line = [first]
  for (const s of segments) for (let k = 0; k <= LABEL_SAMPLES; k++) line.push(bezierAt(s, k / LABEL_SAMPLES))
  line.push(last)
  const len = line.slice(1).map((p, i) => Math.hypot(p.x - line[i].x, p.y - line[i].y))
  let half = len.reduce((sum, l) => sum + l, 0) / 2
  let i = 0
  while (i < len.length - 1 && half > len[i]) half -= len[i++]
  const f = len[i] === 0 ? 0 : half / len[i]
  return { path, labelX: line[i].x + (line[i + 1].x - line[i].x) * f, labelY: line[i].y + (line[i + 1].y - line[i].y) * f }
}

/**
 * The control points of one edge. A forward edge runs from the source handle (right side) through the route's interior to the
 * target handle (left side), so it stays on its handles while nodes move. A backward edge — a preset cycle, which dagre lays out
 * reversed so its route runs right to left — runs against both handles: joined to them it would cross both nodes' bodies and hide
 * where the cycle closes, so it keeps dagre's own ends, which dagre clips to the node borders (they move with the route).
 */
export function edgePoints(source: XY, target: XY, route: readonly XY[]): XY[] {
  if (route.length >= 2 && route[route.length - 1].x < route[0].x) return [...route]
  return [source, ...route.slice(1, -1), target]
}

function weighted(...terms: [XY, number][]): XY {
  let x = 0
  let y = 0
  let w = 0
  for (const [p, k] of terms) {
    x += p.x * k
    y += p.y * k
    w += k
  }
  return { x: x / w, y: y / w }
}

function bezierAt([p0, p1, p2, p3]: Cubic, t: number): XY {
  const u = 1 - t
  const w0 = u * u * u
  const w1 = 3 * u * u * t
  const w2 = 3 * u * t * t
  const w3 = t * t * t
  return { x: w0 * p0.x + w1 * p1.x + w2 * p2.x + w3 * p3.x, y: w0 * p0.y + w1 * p1.y + w2 * p2.y + w3 * p3.y }
}

function RoutedEdge({
  sourceX,
  sourceY,
  targetX,
  targetY,
  data,
  style,
  markerEnd,
  label,
  labelStyle,
  labelShowBg,
  labelBgStyle,
  labelBgPadding,
  labelBgBorderRadius,
  interactionWidth,
}: EdgeProps<RoutedFlowEdge>) {
  const { path, labelX, labelY } = routedPath(
    edgePoints({ x: sourceX, y: sourceY }, { x: targetX, y: targetY }, data?.route ?? []),
  )
  return (
    <BaseEdge
      path={path}
      labelX={labelX}
      labelY={labelY}
      label={label}
      labelStyle={labelStyle}
      labelShowBg={labelShowBg}
      labelBgStyle={labelBgStyle}
      labelBgPadding={labelBgPadding}
      labelBgBorderRadius={labelBgBorderRadius}
      style={style}
      markerEnd={markerEnd}
      interactionWidth={interactionWidth}
    />
  )
}

export default memo(RoutedEdge)
