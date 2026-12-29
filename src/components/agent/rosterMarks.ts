// The agent tree's ⛔ / ⚠ per row, from the daemon's `agent.rosterSummary` row and the ADR-0173 last-failure rule — no other
//   inference about an agent's presets is made here (the summary is the one source). A row keeps one symbol (ADR-0173): the
//   mark, when there is one, takes the status symbol's place, and a running row keeps its status symbol (running wins) with
//   the mark's lines in its hover only — except what its backend and mode leave out (a codex terminal's omissions), which a
//   running row also shows as a ⚠ beside its status symbol (ADR-0503 d1).
// ADR-0173 · ADR-0387 · ADR-0503

import type { RosterSummaryRow } from '../../../crates/engram-dashboard-agent/bindings/RosterSummaryRow'
import type { AgentFailureKind } from '../../api/types'
import { t } from '../../i18n'
import { blockReasonText, blockReasonTooltip, launchNoticeText } from '../../lib/launchText'
import { failureLine } from './failureKinds'
import { isFailureBlocked, type RowMarkKind } from './statusGlyph'

/**
 * A row's mark: `kind` = the symbol it takes (`null` = none — a running row), `lines` = what it says in the row's hover, one
 * entry per reason; `blockReasons` = they are the summary's launch-block reasons (`reasons` · `last_refusal`, two lines each,
 * `blockReasonTooltip`), which the hover says instead of the launch block this page was refused with, once they are newer (main's Q7).
 */
export interface RowMark {
  kind: RowMarkKind
  lines: string[]
  blockReasons: boolean
  /**
   * A running row's ⚠ beside its status symbol — the summary's omissions, one per line; absent when the row is not up (its
   * own mark says it there) or nothing is left out. Skipped rows never come here: on a running row they stay hover-only.
   */
  // ADR-0503 d1
  beside?: string[]
}

function isUp(status: string): boolean {
  return status === 'Running' || status === 'Exiting'
}

/**
 * The row's mark (main's default Q7): ⛔ when the summary says `blocked` or the ADR-0173 last-failure rule fires — hover = the
 * summary's reasons first, else the last-failure line; ⚠ only when neither, for a summary `warning` (skipped rows, or what the
 * backend and mode leave out — a codex terminal's omissions); else none. An agent with no user preset gets nothing (PRD R61) —
 * its summary row is `none`. A running row's omissions also come as `beside`, whatever the severity (ADR-0503 d1). `null` = no
 * mark and no hover lines.
 */
export function rowMark(
  summary: RosterSummaryRow | undefined,
  status: string,
  lastFailure: AgentFailureKind | null,
  lastFailureReason: string | null = null,
): RowMark | null {
  const up = isUp(status)
  const kindIfDown = (kind: RowMarkKind): RowMarkKind => (up ? null : kind)
  const besideLines = up && summary ? summary.omissions.map(launchNoticeText) : []
  const beside = besideLines.length > 0 ? { beside: besideLines } : {}
  const summaryBlocked = summary?.severity === 'blocked'
  if (summaryBlocked || isFailureBlocked(status, lastFailure)) {
    const reasons = summaryBlocked ? [...summary.reasons, ...summary.last_refusal].map(blockReasonTooltip) : []
    if (reasons.length > 0) return { kind: kindIfDown('blocked'), lines: reasons, blockReasons: true, ...beside }
    // ADR-0475: a preparing launch's failure carries the store's reason (`last_failure_reason`), which takes the action's place.
    const line = failureLine(lastFailure, lastFailureReason)
    return { kind: kindIfDown('blocked'), lines: line === null ? [] : [line], blockReasons: false, ...beside }
  }
  if (summary?.severity === 'warning') {
    const lines = [
      ...summary.skipped.map(row => t('presetEditor.skippedLine', { reason: blockReasonText(row) })),
      ...summary.omissions.map(launchNoticeText),
    ]
    return { kind: kindIfDown('warning'), lines, blockReasons: false, ...beside }
  }
  return besideLines.length > 0 ? { kind: null, lines: besideLines, blockReasons: false, beside: besideLines } : null
}
