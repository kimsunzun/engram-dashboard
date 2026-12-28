// placeFloating — the one placement rule: preferred side, then flip, then shift inside the boundary. A menu at a point inside the window
// has its tests in `SlotContextMenu.test.tsx`; these cover the boundary, element anchors and the card's full height.

import { describe, expect, it } from 'vitest'

import { ANCHOR_GAP, FLOATING_MARGIN, placeFloating, type Rect } from './floatingPlacement'

const WINDOW: Rect = { left: 0, top: 0, right: 1000, bottom: 800 }
const rect = (left: number, top: number, width: number, height: number): Rect => ({ left, top, right: left + width, bottom: top + height })

describe('placeFloating — point anchor inside a boundary that is not the window', () => {
  // A boundary away from the origin: the flip and shift tests must use its edges, not 0 and the window size.
  const AREA = rect(200, 100, 400, 300) // right 600, bottom 400

  it('opens to the lower right of the point, the gap away on both axes', () => {
    expect(placeFloating({ anchor: { kind: 'point', x: 250, y: 150 }, size: { width: 100, height: 50 }, boundary: AREA, gap: 8 })).toEqual({
      left: 258,
      top: 158,
    })
  })

  it('flips on the axis that would cross the boundary\'s far edge', () => {
    const p = placeFloating({ anchor: { kind: 'point', x: 550, y: 150 }, size: { width: 100, height: 50 }, boundary: AREA, gap: 8 })
    expect(p).toEqual({ left: 550 - 8 - 100, top: 158 })
  })

  it('pushes from the boundary\'s near edge (plus the margin) when neither side fits', () => {
    // 395 wide in a 400-wide area at x 230: the right side ends at 633 > 600, the left side starts at -173 < 200.
    const p = placeFloating({ anchor: { kind: 'point', x: 230, y: 150 }, size: { width: 395, height: 50 }, boundary: AREA, gap: 8 })
    expect(p.left).toBe(AREA.left + FLOATING_MARGIN)
  })
})

describe('placeFloating — an anchor outside the boundary still places the box inside it', () => {
  const AREA = rect(100, 100, 500, 400) // right 600, bottom 500
  const at = (x: number, y: number) => placeFloating({ anchor: { kind: 'point', x, y }, size: { width: 100, height: 50 }, boundary: AREA, gap: 8 })

  it('left of the boundary: pushed in from its left edge', () => {
    expect(at(10, 200).left).toBe(100 + FLOATING_MARGIN)
  })

  it('right of the boundary (a window shrunk past the anchor): pushed in from its right edge', () => {
    expect(at(700, 200).left).toBe(600 - 100 - FLOATING_MARGIN)
  })

  it('above the boundary: pushed in from its top edge', () => {
    expect(at(200, 10).top).toBe(100 + FLOATING_MARGIN)
  })

  it('below the boundary: pushed in from its bottom edge', () => {
    expect(at(200, 650).top).toBe(500 - 50 - FLOATING_MARGIN)
  })

  it('a box that fits the boundary only without the margin stays inside it (horizontal)', () => {
    const narrow = rect(100, 100, 400, 400) // right 500
    const p = placeFloating({ anchor: { kind: 'point', x: 10, y: 200 }, size: { width: 398, height: 50 }, boundary: narrow, gap: 8 })
    expect(p.left).toBe(500 - 398)
    expect(p.left).toBeGreaterThanOrEqual(100)
  })

  it('a box that fits the boundary only without the margin stays inside it (vertical)', () => {
    const short = rect(100, 100, 400, 400) // bottom 500
    const p = placeFloating({ anchor: { kind: 'point', x: 200, y: 10 }, size: { width: 50, height: 398 }, boundary: short, gap: 8 })
    expect(p.top).toBe(500 - 398)
    expect(p.top).toBeGreaterThanOrEqual(100)
  })

  it('an element left of the boundary, box on its right side: pushed in, not beside the element', () => {
    const p = placeFloating({ anchor: { kind: 'side', rect: rect(0, 200, 50, 20), side: 'right' }, size: { width: 100, height: 50 }, boundary: AREA, gap: 0 })
    expect(p.left).toBe(100 + FLOATING_MARGIN)
  })
})

describe('placeFloating — element anchor on a side', () => {
  const button = rect(100, 100, 80, 20) // right 180, bottom 120

  it('below: under the element, the gap away, aligned with its left edge', () => {
    expect(placeFloating({ anchor: { kind: 'side', rect: button, side: 'bottom' }, size: { width: 200, height: 150 }, boundary: WINDOW, gap: 4 })).toEqual({
      left: 100,
      top: 124,
    })
  })

  it('the gap defaults to ANCHOR_GAP', () => {
    expect(placeFloating({ anchor: { kind: 'side', rect: button, side: 'bottom' }, size: { width: 200, height: 150 }, boundary: WINDOW }).top).toBe(
      120 + ANCHOR_GAP,
    )
  })

  it('below flips above the element when there is no room under it', () => {
    const low = rect(100, 700, 80, 20)
    expect(placeFloating({ anchor: { kind: 'side', rect: low, side: 'bottom' }, size: { width: 200, height: 150 }, boundary: WINDOW, gap: 4 }).top).toBe(
      700 - 4 - 150,
    )
  })

  it('above is preferred when asked, and flips below when there is no room over it', () => {
    const p = (r: Rect) => placeFloating({ anchor: { kind: 'side', rect: r, side: 'top' }, size: { width: 200, height: 150 }, boundary: WINDOW, gap: 4 }).top
    expect(p(rect(100, 500, 80, 20))).toBe(500 - 4 - 150)
    expect(p(rect(100, 50, 80, 20))).toBe(70 + 4)
  })

  it('the cross axis is pushed inside when the aligned edge would cross the boundary', () => {
    const nearRight = rect(900, 100, 80, 20)
    expect(placeFloating({ anchor: { kind: 'side', rect: nearRight, side: 'bottom' }, size: { width: 200, height: 150 }, boundary: WINDOW, gap: 4 }).left).toBe(
      1000 - 200 - FLOATING_MARGIN,
    )
  })

  it('right and left: beside the element, aligned with its top, flipping to the other side', () => {
    const row = rect(300, 200, 200, 24) // right 500
    const right = (r: Rect) => placeFloating({ anchor: { kind: 'side', rect: r, side: 'right' }, size: { width: 300, height: 100 }, boundary: WINDOW, gap: 0 })
    expect(right(row)).toEqual({ left: 500, top: 200 })
    expect(right(rect(650, 200, 200, 24)).left).toBe(650 - 300)
    const left = placeFloating({ anchor: { kind: 'side', rect: row, side: 'left' }, size: { width: 250, height: 100 }, boundary: WINDOW, gap: 0 })
    expect(left).toEqual({ left: 300 - 250, top: 200 })
  })

  it('a box taller than the boundary keeps its top visible (the margin wins over the bottom edge)', () => {
    const p = placeFloating({ anchor: { kind: 'side', rect: button, side: 'bottom' }, size: { width: 200, height: 900 }, boundary: WINDOW, gap: 4 })
    expect(p.top).toBe(FLOATING_MARGIN)
  })
})

describe('placeFloating — the detail card\'s full-height placement', () => {
  const card = { width: 320, height: 40 } // its own height is ignored

  it('agent slot: outside the right of the slot, top and height of the window around it', () => {
    const slot = rect(100, 300, 400, 200) // right 500
    expect(placeFloating({ anchor: { kind: 'fullHeight', rect: slot, side: 'right', area: WINDOW }, size: card, boundary: WINDOW, gap: 0 })).toEqual({
      left: 500,
      top: 0,
      height: 800,
    })
  })

  it('agent slot: flips outside the left when the right has no room', () => {
    const slot = rect(500, 300, 400, 200) // right 900
    expect(placeFloating({ anchor: { kind: 'fullHeight', rect: slot, side: 'right', area: WINDOW }, size: card, boundary: WINDOW, gap: 0 }).left).toBe(
      500 - 320,
    )
  })

  it('agent slot filling the window: pushed inside, covering the slot from its left edge', () => {
    const slot = rect(0, 0, 1000, 800)
    expect(placeFloating({ anchor: { kind: 'fullHeight', rect: slot, side: 'right', area: WINDOW }, size: card, boundary: WINDOW, gap: 0 }).left).toBe(
      FLOATING_MARGIN,
    )
  })

  it('an area reaching past the boundary is cut to the boundary', () => {
    const slot = rect(100, 300, 400, 200)
    const tall = rect(0, -50, 1000, 900) // top -50, bottom 850
    expect(placeFloating({ anchor: { kind: 'fullHeight', rect: slot, side: 'right', area: tall }, size: card, boundary: WINDOW, gap: 0 })).toEqual({
      left: 500,
      top: 0,
      height: 800,
    })
  })

  it('an area wholly outside the boundary falls back to the boundary\'s top and height', () => {
    const slot = rect(100, 300, 400, 200)
    const below = rect(0, 900, 1000, 100) // top 900, bottom 1000 — under the 800-high window
    expect(placeFloating({ anchor: { kind: 'fullHeight', rect: slot, side: 'right', area: below }, size: card, boundary: WINDOW, gap: 0 })).toEqual({
      left: 500,
      top: 0,
      height: 800,
    })
  })

  it('a collapsed area inside the boundary keeps its height of 0 (not the outside fallback)', () => {
    const slot = rect(100, 300, 400, 200)
    const collapsed = rect(0, 400, 1000, 0) // top 400, bottom 400
    expect(placeFloating({ anchor: { kind: 'fullHeight', rect: slot, side: 'right', area: collapsed }, size: card, boundary: WINDOW, gap: 0 })).toEqual({
      left: 500,
      top: 400,
      height: 0,
    })
  })

  it('a collapsed area outside the boundary falls back to the boundary', () => {
    const slot = rect(100, 300, 400, 200)
    const collapsed = rect(0, 900, 1000, 0)
    expect(placeFloating({ anchor: { kind: 'fullHeight', rect: slot, side: 'right', area: collapsed }, size: card, boundary: WINDOW, gap: 0 })).toEqual({
      left: 500,
      top: 0,
      height: 800,
    })
  })

  it('library: on the left edge of the right-hand area, its top and height those of that area, not of the window', () => {
    const rightArea = rect(650, 60, 350, 700) // bottom 760
    expect(placeFloating({ anchor: { kind: 'fullHeight', rect: rightArea, side: 'left', area: rightArea }, size: card, boundary: WINDOW, gap: 0 })).toEqual({
      left: 650 - 320,
      top: 60,
      height: 700,
    })
  })
})

describe('placeFloating — side anchor with `corner`', () => {
  const size = { width: 240, height: 200 }
  const at = (summary: Rect) => placeFloating({ anchor: { kind: 'side', side: 'bottom', corner: true, rect: summary }, size, boundary: WINDOW })
  const menu = ({ left, bottom }: Rect) => placeFloating({ anchor: { kind: 'point', x: left, y: bottom }, size, boundary: WINDOW })

  it('below the rectangle, and from left to right, it is where a menu opened at its lower left corner is', () => {
    for (const left of [0, 10, 700, 752, 753, 990]) expect(at(rect(left, 10, 200, 40))).toEqual(menu(rect(left, 10, 200, 40)))
  })

  it('flips to above the rectangle, not above its lower edge', () => {
    expect(at(rect(10, 700, 300, 60)).top).toBe(700 - ANCHOR_GAP - 200)
  })

  it('with no room on either side it is pushed from the lower edge, so it covers as little of the rectangle as it can', () => {
    const tall = { width: 240, height: 700 }
    const summary = rect(10, 60, 300, 32)
    const { top } = placeFloating({ anchor: { kind: 'side', side: 'bottom', corner: true, rect: summary }, size: tall, boundary: rect(0, 0, 1000, 796) })
    expect(top).toBe(summary.bottom)
  })
})
