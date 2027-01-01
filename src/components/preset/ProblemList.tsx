// The problem list under the editor's head (PRD R51 · SD44): one line per problem in the daemon's words (`blockReasonText`, the
//   same wording as the row marks), ⚠ for what a launch skips and ⛔ in the blocking colour for what blocks it, then the launch
//   notices the host puts in (an agent's codex terminal omissions — SD19) as ⚠ lines that press nowhere. Hidden when empty;
//   a long list shows its first lines, then "+N more". A line whose problem names a row is pressable — the editor then takes the
//   person to that row.

import { useState } from 'react'

import type { ProblemRow } from '../../api/busTypes'
import { t } from '../../i18n'
import { blockReasonText } from '../../lib/launchText'
import { TextLink } from '../ui/Button'
import { SoftDisabledButton } from '../ui/SoftDisabledButton'
import { severityOf } from './presetProblems'

/** Lines shown before "+N more" (SD44). */
export const PROBLEM_LINES_SHOWN = 5
/** The most of the editor's height the list takes once opened in full — past it the list scrolls, so the rows keep their room. */
export const PROBLEM_LIST_MAX_HEIGHT = '40%'
// The list cuts a line at the editor's width, and in a small window or a dialog that hides the reason, which stands last.
/** Lets the lines of a `ProblemList` below it wrap (its `p` / `button` under `data-problem-list`). */
export const WHOLE_REASONS = '[&_[data-problem-list]_:is(p,button)]:whitespace-normal [&_[data-problem-list]_:is(p,button)]:wrap-anywhere'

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
                <p className="truncate px-1 py-0.5" title={line.notice}>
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
                <SoftDisabledButton
                  // The ring inside: the list cuts what is outside its lines.
                  className="w-full truncate rounded-[var(--radius-control)] px-1 py-0.5 text-left hover:bg-[var(--row-hover-bg)] focus-visible:outline-offset-[-2px]"
                  title={text}
                  onClick={() => onPress(row)}
                >
                  {content}
                </SoftDisabledButton>
              ) : (
                <p className="truncate px-1 py-0.5" title={text}>
                  {content}
                </p>
              )}
            </li>
          )
        })}
      </ul>
      {hidden > 0 ? (
        <TextLink className="m-1" onClick={() => setAll(true)}>
          {t('presetEditor.more', { n: String(hidden) })}
        </TextLink>
      ) : null}
    </div>
  )
}
