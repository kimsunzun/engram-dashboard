// ADR-0227: area frame default metrics report (TRD §2d) — once per webview, when a leaf mounts, that leaf's border element is measured and sent with `report_ui_metrics`; again when the main pointer changes, because the minimum area does (`minPanePx`). The shell computes area px from this and the window canvas, never asking the screen.
// State is module-scoped: what was sent is one per webview, and a reload re-executes the module and resets it; at boot N leaves mount at once and all share the one report in progress.
// Kept apart from the component file for the same reason as `windowCanvasReport.ts` (HMR re-executes only the modified module · Fast Refresh boundary).

import { invoke } from '@tauri-apps/api/core'
import type { CSSProperties } from 'react'

import type { UiMetrics } from '../../api/layoutTypes'
import { coarsePointer } from '../../device/pointer'
import { retryAsync } from '../../util/retryInvoke'
import { minPanePx } from './splitPreview'

interface UiMetricsReportState {
  /** The minimum area the shell has, from the last report it answered with success; `null` = none yet. */
  reported: number | null
  /** The job being sent now (including retry waits) and its minimum area. Cleared when it ends regardless of success or failure. */
  inFlight: { minPane: number; job: Promise<void> } | null
}

/**
 * Area frame border — worn together by a leaf (`LayoutLeaf`) and the empty canvas of waiting mode (`WindowLayout`). The metrics are this border's measured value, so if the two diverge the shell's area content is off.
 * ★Do not merge into a shorthand (`border`)★: mixing the width with `var()` in one declaration stops jsdom giving the computed width, so the metrics measurement cannot be tested.
 */
export const SLOT_FRAME_BORDER = {
  borderWidth: 1,
  borderStyle: 'solid',
  borderColor: 'var(--border)',
} as const satisfies CSSProperties

// Initialization replaces the whole state object, so the response of a job that left before it is written only to the discarded object.
let uiMetricsReport: UiMetricsReportState = { reported: null, inFlight: null }

/** The four computed border widths of the area border element (CSS px) + the minimum area. null if any one width does not read as a finite number. */
export function measureUiMetrics(borderEl: Element): UiMetrics | null {
  const cs = getComputedStyle(borderEl)
  const t = parseFloat(cs.borderTopWidth)
  const r = parseFloat(cs.borderRightWidth)
  const b = parseFloat(cs.borderBottomWidth)
  const l = parseFloat(cs.borderLeftWidth)
  if (![t, r, b, l].every(Number.isFinite)) return null
  return { frame_insets: { t, r, b, l }, min_pane_px: minPanePx(coarsePointer()) }
}

/**
 * If this webview has not yet successfully sent the metrics with the minimum area of now, measure `borderEl` and send; if sending, wait together for that job, and send after it when it carries another minimum. After a bounded retry (`retryAsync`) failure, leave an error and keep it cleared so the next call (next leaf mount) tries again. The returned promise does not reject.
 */
export function reportUiMetrics(borderEl: Element): Promise<void> {
  const st = uiMetricsReport
  const minPane = minPanePx(coarsePointer())
  if (st.inFlight !== null) {
    const { job } = st.inFlight
    return st.inFlight.minPane === minPane ? job : job.then(() => reportUiMetrics(borderEl))
  }
  if (st.reported === minPane) return Promise.resolve()
  const metrics = measureUiMetrics(borderEl)
  if (metrics === null) {
    // The shell rejects a non-finite inset — sending it only exhausts retries.
    console.error('[uiMetricsReport] could not read the area border width as a number, not reporting:', borderEl)
    return Promise.resolve()
  }
  const job = retryAsync(() => invoke<void>('report_ui_metrics', { metrics }), {
    onRetry: (err, attempt) => console.warn(`[uiMetricsReport] report_ui_metrics retry ${attempt}:`, err),
  }).then(
    () => {
      st.reported = metrics.min_pane_px
      st.inFlight = null
    },
    err => {
      st.inFlight = null
      console.error('[uiMetricsReport] report_ui_metrics final failure (retries exhausted):', err)
    },
  )
  st.inFlight = { minPane, job }
  return job
}

/** Test only — reset module state (isolation between tests). Do not call from production code. */
export function __resetUiMetricsReportForTest(): void {
  uiMetricsReport = { reported: null, inFlight: null }
}
