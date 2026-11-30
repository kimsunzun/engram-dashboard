// Points along an SVG path drawn by the reference graph's edges, for tests that check where the drawn curve goes.

import type { XY } from '../layout'

/** Points along an SVG path of one M and then L / C commands: each straight piece's end, `steps` + 1 points on each cubic. */
export function samplePath(path: string, steps = 32): XY[] {
  const out: XY[] = []
  let p0: XY = { x: 0, y: 0 }
  for (const [, cmd, args] of path.matchAll(/([MLC])([^MLC]*)/g)) {
    const n = args.trim().split(/[ ,]+/).map(Number)
    if (cmd === 'C') {
      const [c1x, c1y, c2x, c2y, x, y] = n
      for (let s = 0; s <= steps; s++) {
        const t = s / steps
        const u = 1 - t
        out.push({
          x: u * u * u * p0.x + 3 * u * u * t * c1x + 3 * u * t * t * c2x + t * t * t * x,
          y: u * u * u * p0.y + 3 * u * u * t * c1y + 3 * u * t * t * c2y + t * t * t * y,
        })
      }
      p0 = { x, y }
    } else {
      p0 = { x: n[0], y: n[1] }
      out.push(p0)
    }
  }
  return out
}
