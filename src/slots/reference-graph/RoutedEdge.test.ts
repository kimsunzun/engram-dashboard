import { describe, expect, it } from 'vitest'

import type { XY } from './layout'
import { routedPath } from './RoutedEdge'
import { samplePath } from './testing/samplePath'

const distance = (a: XY, b: XY) => Math.hypot(a.x - b.x, a.y - b.y)

describe('routedPath', () => {
  // The shape of an edge to the next rank in the running app: dagre's middle point sits level with the target, not the source.
  const nextRank = [
    { x: 190, y: 163 },
    { x: 230, y: 173 },
    { x: 270, y: 173 },
  ]
  const points = [
    { x: 0, y: 50 },
    { x: 40, y: 60 },
    { x: 175, y: 20 },
    { x: 310, y: 20 },
    { x: 350, y: 30 },
  ]

  it('starts exactly at the source handle and ends exactly at the target handle', () => {
    for (const route of [nextRank, points]) {
      const { path } = routedPath(route)
      expect(path).toMatch(/^M [^MLC]+ L [^MLC]+( C [^MLC]+)+ L [^MLC]+$/)
      const curve = samplePath(path)
      expect(curve[0]).toEqual(route[0])
      expect(curve[curve.length - 1]).toEqual(route[route.length - 1])
    }
  })

  it('never turns back in x on a route whose x only grows, and stays within the y range of its points', () => {
    for (const route of [nextRank, points]) {
      const curve = samplePath(routedPath(route).path, 64)
      const ys = route.map(p => p.y)
      curve.slice(1).forEach((p, i) => expect(p.x).toBeGreaterThanOrEqual(curve[i].x - 1e-9))
      for (const p of curve) {
        expect(p.y).toBeGreaterThanOrEqual(Math.min(...ys) - 1e-9)
        expect(p.y).toBeLessThanOrEqual(Math.max(...ys) + 1e-9)
      }
    }
  })

  it('passes near every interior point, and through it where its neighbours are in line with it', () => {
    const curve = samplePath(routedPath(points).path, 256)
    for (let k = 1; k < points.length - 1; k++) {
      const bound = (distance(points[k - 1], points[k]) + distance(points[k + 1], points[k])) / 6
      const nearest = Math.min(...curve.map(p => distance(p, points[k])))
      expect(nearest).toBeLessThanOrEqual(bound + 0.5)
      expect(nearest).toBeLessThan(distance(points[k - 1], points[k]) / 2)
    }
    const inLine = samplePath(
      routedPath([
        { x: 0, y: 0 },
        { x: 50, y: 10 },
        { x: 100, y: 10 },
        { x: 150, y: 10 },
        { x: 200, y: 0 },
      ]).path,
      256,
    )
    expect(Math.min(...inLine.map(p => distance(p, { x: 100, y: 10 })))).toBeLessThan(0.5)
  })

  it('puts the label on the curve at its middle: the centre of a symmetric route, the middle of a straight one', () => {
    const symmetric = routedPath([
      { x: 0, y: 0 },
      { x: 100, y: 40 },
      { x: 200, y: 0 },
    ])
    expect(symmetric.labelX).toBeCloseTo(100)
    const curve = samplePath(
      routedPath([
        { x: 0, y: 0 },
        { x: 100, y: 40 },
        { x: 200, y: 0 },
      ]).path,
      256,
    )
    expect(Math.min(...curve.map(p => distance(p, { x: symmetric.labelX, y: symmetric.labelY })))).toBeLessThan(0.5)
    expect(symmetric.labelY).toBeGreaterThan(0)
    const straight = routedPath([
      { x: 0, y: 10 },
      { x: 300, y: 10 },
    ])
    expect(straight.labelX).toBeCloseTo(150)
    expect(straight.labelY).toBeCloseTo(10)
  })
})
