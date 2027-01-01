// TRD S21-slot-docking §4-1 `measure.ts`: the tab bar's single DOM measuring — tab bar row rectangle · width the heads can use · `+` width (+ the tab bar zone base computed from it — `stripZoneArea`).
// ★Heads are not measured★ — tab bounds accumulate `layout.ts` widths (ideal bounds); during a drag heads are drawn moved (stepping aside · dragged tab x), so a measured head differs from the ideal position.

import type { RectCss } from '../dock/overlayTypes'
import { TAB_STANDARD_W, TAB_STRIP_INSET, tabStripLayout } from './layout'
import { idealBounds, type StripBounds } from './reorderGeometry'

/**
 * Elements to measure. `row` = the tab bar row — the left of its rectangle is the left of the first tab and top · bottom are the tab bar row (a row without left padding · border).
 * `add` = the `+` button (`null` if absent — that width is not subtracted).
 */
export interface StripDom {
  row: Element
  add: Element | null
}

/** Values measured once — coordinates are viewport CSS px. */
export interface StripMeasure {
  row: RectCss
  /** Left of the first tab = left of the drag area (= 0 of the order-move coordinates inside the tab bar). */
  left: number
  /** Width the heads can use = row width − `+` width (`layout.ts` · `available` of `dragAreaWidth`). */
  available: number
  /** `+` box width (0 if absent) — the right end of the tab bar zone (`stripZoneArea`). */
  addWidth: number
}

export function measureStrip(dom: StripDom): StripMeasure {
  const r = dom.row.getBoundingClientRect()
  const addW = dom.add === null ? 0 : dom.add.getBoundingClientRect().width
  return {
    row: { x0: r.left, y0: r.top, x1: r.right, y1: r.bottom },
    left: r.left,
    available: r.width - addW,
    addWidth: addW,
  }
}

/**
 * The x where `+` stands (tab bar coordinates — left of the first tab 0) = the right end of the last visible head · 0 if there is no visible head. The position where the tab bar draws `+` and
 * the right end of the tab bar zone (`stripZoneArea`) use this one value.
 */
export function tabsEnd(B: StripBounds): number {
  return B.lastVisible < 0 ? 0 : B.tabs[B.lastVisible].x1
}

/**
 * Base rectangle of the tab bar zone (viewport CSS px — `bands.stripZone` widens it above and below). Horizontal = the empty width `inset` before the first tab (`TAB_STRIP_INSET` — its left flare; before a title `COMPACT_INSET`; a drop there goes before it) ~ `+` right end (no `+` → right end of the last visible head; no visible head → `+` only), cut at the tab bar row's right end (beyond it the tab bar clips). To its right (empty space · empty draggable area · number badge · window buttons) is not the zone — dropping gives a new window (its own tab is detached).
 * Vertical = top to bottom of `title` (the title row holding the tab bar, top margin included) if present, otherwise the tab bar row.
 */
// T-66: only where tabs are (first tab ~ `+`) is the tab bar zone; its own tab too, past `+`, is outside (detached), and the canvas top under the right of `+` is the outer top band.
// ADR-0303 — Chrome-style title bar
export function stripZoneArea(
  m: StripMeasure,
  bounds: StripBounds,
  title: { top: number; bottom: number } | null,
  inset: number = TAB_STRIP_INSET,
): RectCss {
  const x0 = m.left - inset
  const x1 = Math.max(m.left, Math.min(m.row.x1, m.left + tabsEnd(bounds) + m.addWidth))
  return title === null
    ? { x0, y0: m.row.y0, x1, y1: m.row.y1 }
    : { x0, y0: title.top, x1, y1: title.bottom }
}

export interface StripBoundsInput {
  available: number | null
  count: number
  /** Position of the tab drawn as active (−1 if none). */
  active: number
  /** Position of the dragged tab — counted as a visible tab even when the layout hides it (`idealBounds`). */
  dragged?: number
  /** Fixed width of closing mode (`closingMode.layoutAvailable`) — applied only to the width computation. */
  widthCap?: number | null
  /** One slot fills the active tab (`tabStripLayout`). */
  activeExpanded?: boolean
  /** Width the one head needs that is drawn as the window's title (`TabBar` `compact`): it takes that, and no more than a tab may. `null` = no such head, or not measured. */
  // ADR-0594
  titleWidth?: number | null
}

/** Ideal bounds of the tab bar — `layout.ts` width · hiding → `idealBounds`. */
export function stripBounds(input: StripBoundsInput): StripBounds {
  if (input.titleWidth != null) {
    const w = Math.min(Math.ceil(input.titleWidth), TAB_STANDARD_W, Math.max(0, Math.floor(input.available ?? Infinity)))
    return idealBounds({ widths: [w], visible: [w > 0] }, input.dragged)
  }
  return idealBounds(tabStripLayout(input.available, input.count, input.active, input.widthCap, input.activeExpanded), input.dragged)
}
