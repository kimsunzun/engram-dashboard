// The problem list under the editor's head (PRD R51 · SD44): one line per problem in the daemon's words (`blockReasonText`, the
//   same wording as the row marks), ⚠ for what a launch skips and ⛔ in the blocking colour for what blocks it, then the launch
//   notices the host puts in (an agent's codex terminal omissions — SD19) as ⚠ lines that press nowhere. Hidden when empty;
//   a long list shows its first lines, then "+N more". A line whose problem names a row is pressable — the editor then takes the
//   person to that row.

import { useState } from 'react'

import type { ProblemRow } from '../../api/busTypes'
import { t } from '../../i18n'
import { blockReasonText } from '../../lib/launchText'
import { severityOf } from './presetProblems'

/** Lines shown before "+N more" (SD44). */
export const PROBLEM_LINES_SHOWN = 5
/** The most of the editor's height the list takes once opened in full — past it the list scrolls, so the rows keep their room. */
export const PROBLEM_LIST_MAX_HEIGHT = '40%'

export function problemLine(row: ProblemRow): string {
  const reason = blockReasonText(row)
  return severityOf(row) === 'warning' ? t('presetEditor.skippedLine', { reason }) : reason
}

export function ProblemMark({ blocking }: { blocking: boolean }) {
  return (
    <span aria-hidden="true" style={{ color: blocking ? 'var(--cue-blocking)' : 'var(--cue-warning)' }}>
      {blocking ? '⛔' : '⚠'}
    </span>
  )
}

type Line = { row: ProblemRow } | { notice: string }

export default function ProblemList({
  rows,
  notices = [],
  canPress,
  onPress,
}: {
  rows: readonly ProblemRow[]
  /** Launch notice lines, already worded — after the problem rows. */
  notices?: readonly string[]
  canPress: (row: ProblemRow) => boolean
  onPress: (row: ProblemRow) => void
}) {
  const [all, setAll] = useState(false)
  const lines: Line[] = [...rows.map(row => ({ row })), ...notices.map(notice => ({ notice }))]
  if (lines.length === 0) return null
  const shown = all ? lines : lines.slice(0, PROBLEM_LINES_SHOWN)
  const hidden = lines.length - shown.length
  return (
    <div
      data-problem-list=""
      className="shrink-0 overflow-y-auto"
      style={{ maxHeight: PROBLEM_LIST_MAX_HEIGHT, borderBottom: '1px solid var(--border)' }}
    >
      <ul aria-label={t('presetEditor.problems')}>
        {shown.map((line, i) => {
          if ('notice' in line) {
            return (
              <li key={i} data-problem-severity="warning" data-problem-notice="">
                <p className="truncate px-1" title={line.notice}>
                  <ProblemMark blocking={false} /> <span>{line.notice}</span>
                </p>
              </li>
            )
          }
          const { row } = line
          const blocking = severityOf(row) === 'blocking'
          const text = problemLine(row)
          const content = (
            <>
              <ProblemMark blocking={blocking} /> <span>{text}</span>
            </>
          )
          return (
            <li
              key={i}
              data-problem-severity={blocking ? 'blocking' : 'warning'}
              style={blocking ? { color: 'var(--cue-blocking)' } : undefined}
            >
              {canPress(row) ? (
                <button
                  type="button"
                  className="w-full truncate rounded px-1 text-left hover:bg-[var(--row-hover-bg)]"
                  title={text}
                  onClick={() => onPress(row)}
                >
                  {content}
                </button>
              ) : (
                <p className="truncate px-1" title={text}>
                  {content}
                </p>
              )}
            </li>
          )
        })}
      </ul>
      {hidden > 0 ? (
        <button type="button" className="rounded px-1 text-muted hover:bg-[var(--row-hover-bg)]" onClick={() => setAll(true)}>
          {t('presetEditor.more', { n: String(hidden) })}
        </button>
      ) : null}
    </div>
  )
}
