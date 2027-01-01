// TRD S21-slot-docking §4-2 "size": sizes carried by the source dragstart — new window inner size (R22 · Chrome `CalculateDraggedWindowSize`) · the dragged tab's original size (R7 — material for the target's attach share) · the point `grab` where the cursor will be in the new window. Unit of `dragSizes` = window px (logical), of `dragGrab` = px of the source's page; the caller converts (`useTabDragSource` `plan` · ADR-0578). Pure.
// ★Mirror of the shell `src-tauri/src/layout/drag_size.rs`★ — the LLM command default (T-65) · the drop validation use the shell version; both read the `drag_size` table of the golden `bands_golden.json` (`dragSize.test.ts`). Margin numbers come from the generated `DOCK_CONSTANTS`.

import type { Insets } from '../../../../src-tauri/bindings/Insets'
import { DOCK_CONSTANTS } from '../../../../src-tauri/bindings/DockConstants'
import type { PointCss } from '../../../../src-tauri/bindings/PointCss'
import type { SizeCss } from '../../../../src-tauri/bindings/SizeCss'
import { COMPACT_ROW_H } from '../../window/compactTitle'
import { tabStripLayout } from '../tabStrip/layout'
import { TITLE_ROW_H } from '../titleRow/metrics'

const { MAXIMIZED_INSET_DIP } = DOCK_CONSTANTS

/** Facts of the source window at drag start (shell `SourceWindow`). */
export interface SourceWindow {
  /** Restored (normal) inner size (`window:frame.restored`) — `null` = unknown (treated as the current size). */
  restored: SizeCss | null
  maximized: boolean
  /** Window frame = outer − inner (`window:frame.insets`). */
  insets: Insets
  /** Current inner size (viewport) — if maximized, the maximized inner size. */
  viewport: SizeCss
  /** Work area of that window's monitor (`screen.availWidth` · `availHeight` — the limit of the outer size). */
  work: SizeCss
  /**
   * Chrome of the new window = viewport − tab canvas — the source's own, since the title row is as high maximized as it is in normal state. A tab whose new window gets the compact row (ADR-0599) finds 8 px less chrome there than counted here.
   */
  chrome: SizeCss
  /** A single-tab popout — that window is moved without a new window (Q34). */
  single: boolean
}

export interface DragSizes {
  /** New window inner size — `null` = single-tab popout (that window is moved at its size as is). */
  size: SizeCss | null
  /** The dragged tab's original size = canvas size (negative becomes 0). */
  original: SizeCss
}

/**
 * Shell `dragged_size` — from `restored`: ① a side larger than the work area `work` becomes `max(0, work − 2 × MAXIMIZED_INSET_DIP)` ② if the source is maximized (`maximized` = that size), each side is at least half of it. ★② comes last so it wins (C5)★ — do not reorder. The three sizes must be on the same side (all outer · all inner).
 */
// ADR-0295
export function draggedSize(restored: SizeCss, maximized: SizeCss | null, work: SizeCss): SizeCss {
  let { w, h } = restored
  if (w > work.w) w = fmax(work.w - 2 * MAXIMIZED_INSET_DIP, 0)
  if (h > work.h) h = fmax(work.h - 2 * MAXIMIZED_INSET_DIP, 0)
  if (maximized !== null) {
    w = fmax(w, maximized.w / 2)
    h = fmax(h, maximized.h / 2)
  }
  return { w, h }
}

/**
 * Shell `drag_sizes` — with two or more tabs: `size` = `draggedSize` converted to an inner size (restore size · else current size / work area − frame / maximized: its inner size), `original` = `size` − chrome. Single-tab popout: no `size`; `original` = (restore size if maximized, else current size) − chrome.
 */
export function dragSizes(s: SourceWindow): DragSizes {
  const canvas = (v: SizeCss): SizeCss => ({ w: fmax(v.w - s.chrome.w, 0), h: fmax(v.h - s.chrome.h, 0) })
  if (s.single) {
    return { size: null, original: canvas(s.maximized && s.restored !== null ? s.restored : s.viewport) }
  }
  const work = { w: s.work.w - (s.insets.l + s.insets.r), h: s.work.h - (s.insets.t + s.insets.b) }
  const size = draggedSize(s.restored ?? s.viewport, s.maximized ? s.viewport : null, work)
  return { size, original: canvas(size) }
}

/** Input of `dragGrab` — coordinates are source viewport CSS px. */
export interface GrabInput {
  /** Pressed point — the new window's tab bar stands at the same height as the source's, unless `toCompact`. */
  pressed: PointCss
  /** Horizontal range of the dragged head at press time. */
  head: { x0: number; x1: number }
  /** Left of the tab drag area (left of the first tab). */
  stripLeft: number
  /**
   * Width the heads can use in the new window's tab bar (`available` of `layout.ts`) — `null` = unknown (standard width). Two or more tabs: from the new window width; maximized single-tab popout: from the restored window width (TRD §3-5).
   */
  headRoom: number | null
  single: boolean
  maximized: boolean
  /** The dragged head is the window's title, as wide as its text (`TabBar` `compact`). Default `false`. */
  // ADR-0594
  compact?: boolean
  /** Dragged out of a full row into a window whose row is compact, which is lower: the point keeps its share of the height. Default `false`. */
  // ADR-0599
  toCompact?: boolean
}

/**
 * The point where the cursor will be in the new window viewport (`DropTo.new_window.grab` · Chrome `GetTabOffsetForDetachedWindow`) = (tab bar left + r × W1, pressed y; into a lower row `toCompact` scales that y) — r = the width ratio of the pressed point inside the head, W1 = the single-tab head width in the new window's tab bar (a title is as wide there as here). A non-maximized single-tab popout is the pressed point as is (already the first tab, W1 = current head width — the shell `Reuse` moves the window by the drag amount · Q34).
 */
// The new window's tab bar left is taken as the source tab bar's (a compact row's stands 7 px further left, and its title may be narrower than W1), and so is its vertical position unless `toCompact` — the new window is a popout, so with main as source that chrome may differ ([untested]; if off the new window comes up shifted from the cursor by that amount).
export function dragGrab(g: GrabInput): PointCss {
  if (g.single && !g.maximized) return { x: g.pressed.x, y: g.pressed.y }
  const width = g.head.x1 - g.head.x0
  const r = width > 0 ? (g.pressed.x - g.head.x0) / width : 0
  const w1 = g.compact ? width : tabStripLayout(g.headRoom, 1, 0).widths[0]
  return { x: g.stripLeft + r * w1, y: g.toCompact ? (g.pressed.y * COMPACT_ROW_H) / TITLE_ROW_H : g.pressed.y }
}

/** Shell `f64::max` — returns the non-NaN side (`Math.max` gives NaN). */
function fmax(a: number, b: number): number {
  if (Number.isNaN(a)) return b
  if (Number.isNaN(b)) return a
  return Math.max(a, b)
}
