// The placement rule of every floating thing (menus, popups, tooltips, the detail card) — pure, so it is unit-tested apart from the DOM.
// ADR-0493 · ADR-0498: one placement part for all of them, the app's own rule (no positioning dependency); a new use adds an option
//   here, never its own placement code.
// Order on the main axis: the preferred side, then the opposite side (flip), then pushed inside the boundary (shift) — covering the anchor is the last resort.

/** Keeps a floating box from sitting flush against the boundary edge when it is pushed inside. */
export const FLOATING_MARGIN = 4

/**
 * Gap between the anchor (opening point) and the menu rectangle — ★larger than the double-click recognition radius★ (ADR-0143 decision 4). Windows treats a second click inside a rectangle around the first as a double-click; its width/height are `SM_CXDOUBLECLK`/`SM_CYDOUBLECLK` (default 4px), so the radius is 2px — 4x here covers a user-doubled tolerance (registry `DoubleClickWidth`).
 * With gap 0 the anchor would sit flush against the menu corner, and double-clicking an empty slot would land the second click on an item and run it — in a lower slot the menu flips upward so `Close` ends up under the cursor, and the layout is not on disk so it cannot be undone.
 */
export const ANCHOR_GAP = 8

/** A rectangle in window coordinates — a `DOMRect` fits as is. */
export interface Rect {
  left: number
  top: number
  right: number
  bottom: number
}

export type Side = 'top' | 'bottom' | 'left' | 'right'

/**
 * What the floating box attaches to.
 * - `point` — a pointer position (context menus): opens toward the lower right, `gap` away on both axes; each axis flips on its own.
 * - `side` — an element's rectangle: on `side` of it, aligned with its start (top for left/right, left for top/bottom); flips to the opposite side.
 *   `corner` (top/bottom) = placed as a menu opened at the rectangle's lower left corner, but clear of the rectangle when it flips up: `gap`
 *   away and flipping on the horizontal axis too, and pushed from that corner when neither side fits (the usage popup).
 * - `fullHeight` — the detail card: placed on `side` of `rect` like `side`, but fixed vertically to `area` (top = area top, height = area height, both kept inside the boundary).
 *   `area` may be other than `rect` — the window around an agent slot, or the library's right-hand area the card attaches to.
 */
export type FloatingAnchor =
  | { kind: 'point'; x: number; y: number }
  | { kind: 'side'; rect: Rect; side: Side; corner?: boolean }
  | { kind: 'fullHeight'; rect: Rect; side: 'left' | 'right'; area: Rect }

export interface PlaceRequest {
  anchor: FloatingAnchor
  /** The floating box's own size, measured. */
  size: { width: number; height: number }
  /** The area it must stay inside — usually the window (`viewportRect()`). */
  boundary: Rect
  /** Distance from the anchor on the main axis (both axes for `point`). Default `ANCHOR_GAP`. */
  gap?: number
}

export interface FloatingPlace {
  left: number
  top: number
  /** Set only for `fullHeight` — the box takes this height instead of its own. */
  height?: number
}

export function viewportRect(): Rect {
  return { left: 0, top: 0, right: window.innerWidth, bottom: window.innerHeight }
}

export function placeFloating({ anchor, size, boundary, gap = ANCHOR_GAP }: PlaceRequest): FloatingPlace {
  if (anchor.kind === 'point') {
    return {
      left: placeOnAxis(anchor.x, anchor.x, size.width, boundary.left, boundary.right, gap, false),
      top: placeOnAxis(anchor.y, anchor.y, size.height, boundary.top, boundary.bottom, gap, false),
    }
  }
  const { rect, side } = anchor
  const before = side === 'left' || side === 'top'
  if (side === 'left' || side === 'right') {
    const left = placeOnAxis(rect.left, rect.right, size.width, boundary.left, boundary.right, gap, before)
    if (anchor.kind === 'fullHeight') {
      const { area } = anchor
      const top = Math.max(area.top, boundary.top)
      const bottom = Math.min(area.bottom, boundary.bottom)
      // An area wholly outside the boundary leaves no height to use — the box takes the boundary's height instead. A collapsed area
      // inside the boundary is not outside: it keeps its height of 0.
      const outside = area.bottom === area.top ? area.top < boundary.top || area.top > boundary.bottom : bottom <= top
      return outside ? { left, top: boundary.top, height: boundary.bottom - boundary.top } : { left, top, height: bottom - top }
    }
    return { left, top: alignOnAxis(rect.top, size.height, boundary.top, boundary.bottom) }
  }
  if (anchor.kind === 'side' && anchor.corner) {
    return {
      left: placeOnAxis(rect.left, rect.left, size.width, boundary.left, boundary.right, gap, false),
      top: placeOnAxis(rect.top, rect.bottom, size.height, boundary.top, boundary.bottom, gap, before, rect.bottom),
    }
  }
  return {
    left: alignOnAxis(rect.left, size.width, boundary.left, boundary.right),
    top: placeOnAxis(rect.top, rect.bottom, size.height, boundary.top, boundary.bottom, gap, before),
  }
}

// ★Flip, do not push★: pushing moves the anchor *inside* the box and puts an item under the cursor; one double-click on a menu opened at the pointer would then run the item under it (Close removes the slot). Flipping keeps the anchor outside in any direction.
// ★gap is added in both directions (ADR-0143 decision 4)★: merely touching the corner lets a double-click's second click land on an item — the gap is applied in this one helper so both axes and directions share the rule.
// Only when it still leaves the boundary after flipping (box larger than the room on either side) does it fall back to pushing from the anchor's start (`from`) — "stays on screen" then beats the anchor rule.
function placeOnAxis(start: number, end: number, size: number, min: number, max: number, gap: number, preferBefore: boolean, from = start): number {
  const after = end + gap
  const before = start - gap - size
  // Both edges are checked: an anchor outside the boundary (a boundary that is not the window, or a window shrunk past it) must not place the box outside too.
  const fitsAfter = after >= min && after + size <= max
  const fitsBefore = before >= min && before + size <= max
  if (preferBefore ? fitsBefore : fitsAfter) return preferBefore ? before : after
  if (preferBefore ? fitsAfter : fitsBefore) return preferBefore ? after : before
  return shiftInside(from, size, min, max)
}

/** Cross axis of an element anchor: aligned with the anchor's start while that fits, else pushed inside. */
function alignOnAxis(start: number, size: number, min: number, max: number): number {
  return start >= min && start + size <= max ? start : shiftInside(start, size, min, max)
}

// A box that fits the boundary only without the margin gives the margin up rather than cross the far edge; a box larger than the boundary
// keeps its start edge visible (the margin wins over the far edge).
function shiftInside(pos: number, size: number, min: number, max: number): number {
  const pushed = Math.max(min + FLOATING_MARGIN, Math.min(pos, max - size - FLOATING_MARGIN))
  return size <= max - min ? Math.min(pushed, max - size) : pushed
}
