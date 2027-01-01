// TRD S26-window-chrome §7-6: the source of truth for the size values of the full title row (page px — the row grows with the window's zoom, ADR-0578). The shell receives them only through the minimum window width report (§7-7). The compact row's own = `../../window/compactTitle.ts` (ADR-0599).

import { minPanePx } from '../splitPreview'
import { TAB_ADD_GAP, TAB_ADD_SIZE, TAB_MIN_ACTIVE_W, TAB_STRIP_INSET } from '../tabStrip/layout'

/** Tab bar height = the visible tab (Chrome's), the 1 px line under the bar included. */
// ADR-0572
export const TAB_BAR_H = 34

// The bar shows this much above the tabs, so a tab reads as a piece rising from it, and a fast upward drag stays inside the source window until the OS drag starts (W13). The same when the window is maximized. It is a window draggable area, but while maximized the part above a head belongs to that head (`TabBar.tsx` `PRESS_ABOVE`).
// ADR-0572, ADR-0303
export const TOP_GAP = 6

/** Height of the full title row. */
export const TITLE_ROW_H = TOP_GAP + TAB_BAR_H

// Empty draggable area minimum = Chromium `FrameGrabHandle::CalculatePreferredSize` — leaves a grabbable spot even when the tab strip is full; not replaced by the number badge.
export const GRAB_MIN_W = 42

/** The settings button's cell — as wide as a one-digit number badge, so the two are spaced alike (ui-rules R41). */
export const SETTINGS_W = 28

/** Number badge width = max(`MARKER_MIN_W`, text width + 2 × `MARKER_PAD`) — one digit = 28. Grows with digits, not clipped. */
export const MARKER_MIN_W = 28
export const MARKER_PAD = 8

// Windows 11 caption button width (convention — untested · S11). Height = row height.
export const CAPTION_BUTTON_W = 46

/** Minimum of a settings window (a pop-out whose only tab holds only the settings slot), the title row included: the page's list 180 and 400 of content beside it. The shell places a new one by the same numbers (`SETTINGS_WINDOW_MIN` in `src-tauri/src/layout/settings_window.rs` — change both). */
// ADR-0587
export const SETTINGS_WINDOW_MIN = { width: 580, height: 480 }

export interface MinWindowSizeInput {
  /** Width left empty for the buttons the OS draws — `leading_inset` of the chrome shape. */
  leadingInset: number
  /** Measured width of the number badge — `null` = the badge and the settings button are not drawn (waiting mode). */
  markerW: number | null
  /** Whether the three window buttons are drawn. */
  buttons: boolean
  /** The main pointer is a finger (`minPanePx`). */
  coarse: boolean
  /** The window is a settings window. */
  settingsWindow: boolean
}

/**
 * Minimum window size (TRD §7-7 · integer page px, rounded up — `minSizeReport.ts` makes window px of it); a settings window's is at least `SETTINGS_WINDOW_MIN`. Width = left margin + the empty width before the first tab + one active tab + `+` box + empty draggable area + settings button and badge + three buttons · height = title row + area minimum. The shell applies it as the OS minimum size only to a normal-size window and widens it to it on opening and when the width grows (`src-tauri/src/pc/chrome`; during maximize it is left in place — the maximized rectangle is the work area · R20). The badge width is not counted below `MARKER_MIN_W` (an unmeasurable 0 is also that value).
 */
export function minWindowSize(input: MinWindowSizeInput): { width: number; height: number } {
  const marker = input.markerW === null ? 0 : SETTINGS_W + Math.max(MARKER_MIN_W, input.markerW)
  const width =
    input.leadingInset +
    TAB_STRIP_INSET +
    TAB_MIN_ACTIVE_W +
    TAB_ADD_GAP +
    TAB_ADD_SIZE +
    GRAB_MIN_W +
    marker +
    (input.buttons ? 3 * CAPTION_BUTTON_W : 0)
  const height = TITLE_ROW_H + minPanePx(input.coarse)
  const least = input.settingsWindow ? SETTINGS_WINDOW_MIN : { width: 0, height: 0 }
  return { width: Math.max(Math.ceil(width), least.width), height: Math.max(height, least.height) }
}
