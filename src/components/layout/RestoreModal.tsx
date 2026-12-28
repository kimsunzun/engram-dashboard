// "Restore the previous screen?" after an abnormal exit — a modal for the main window only (TRD S21-storage §6-7).
// ★While up, main cannot be used★ except for its title row — moving, minimizing, maximizing and hiding main answer nothing, and the question is there when it comes back (ADR-0540). The shared `Modal` holds all the locks from the commit that draws the question: the rest of the window inert (modal stack), Tab kept inside, the shortcut dispatcher stopped (N4), the focus inside. The dispatcher lets edit targets (xterm · chat input) pass, so stopping it alone does not block typing beneath — the locks are one set. On the modal stack (a portal to the document body — ADR-0429) the approval popup and it stack: the newer one is on top and the other goes inert beneath it.
// ADR-0547: ★it comes up by itself★ (`appearedByItself`) — at startup, under a click aimed at something else: its buttons do nothing for the first second it can be read, and the focus is on the dialog box, never on a button. Esc and a press outside the box never close it.
// ★Closing is decided by state★, not by a button press: when the state pulled again after the answer or `restore:changed` (including an answer sent over the bus) is no longer `awaiting`, `AppLayout` withdraws this. On failure it stays `awaiting` so it can be answered again.
// ★Only the human UI is blocked★ — other windows (tree · popout) and LLM bus commands are not.
// ★What it shows is only what the bus `restore.status` carries★ — save time · number of windows · number of tabs.

import { useState } from 'react'

import type { RestoreView } from '../../api/restoreClient'
import { tagged, useDaemonWait, WaitButton, type WaitResult } from '../ui/daemonWait'
import { Dialog } from '../ui/Dialog'
import { t } from '../../i18n'
import { perLanguage } from '../../i18n/intlLocale'

// ADR-0373: in the locale of the UI language.
const savedAtFormat = perLanguage(
  locale =>
    new Intl.DateTimeFormat(locale, {
      year: 'numeric',
      month: 'numeric',
      day: 'numeric',
      hour: '2-digit',
      minute: '2-digit',
      hourCycle: 'h23',
    }),
)

/**
 * Unix milliseconds → date · time in this PC's time zone; `null` for a value not representable as a `Date` (outside ±8.64e15 · not finite).
 */
export function formatSavedAt(ms: number): string | null {
  const at = new Date(ms)
  // ★Unfiltered, `format` throws a RangeError and the whole screen — not the modal — goes to the error boundary★: the shell carries the copy's `saved_at_ms` as a u64 as is and the copy is the disk bytes as is, so a corrupted or hand-edited file exceeds this range.
  return Number.isNaN(at.getTime()) ? null : savedAtFormat().format(at)
}

interface Props {
  /** The state where `crash_copy === 'awaiting'`. */
  status: RestoreView
  /** Resolves after sending the answer and pulling the state again — failure is a reject (`RestoreClient.answer`). */
  onAnswer: (accept: boolean) => Promise<unknown>
}

export default function RestoreModal({ status, onAnswer }: Props) {
  // Both answers are one lock group (settings-ui-conventions rule 6).
  const wait = useDaemonWait()
  const [failed, setFailed] = useState(false)

  const answer = (accept: boolean) => ({
    wait,
    action: () => {
      setFailed(false)
      return tagged('restoreAnswer', () => onAnswer(accept))
    },
    onOutcome: (result: WaitResult<unknown>) => setFailed('failed' in result || 'noAnswer' in result),
  })

  const { windows, tabs } = status
  const savedAt = status.saved_at_ms === null ? null : formatSavedAt(status.saved_at_ms)
  // `null` does not come while asking — if it does, put it on the "deletes · cannot be undone" side; saying it stays and then deleting is worse than the opposite.
  const warning = status.durable === false ? t('restore.rejectWarningNotSaving') : t('restore.rejectWarning')

  return (
    <Dialog
      testId="restore-overlay"
      role="alertdialog"
      title={t('restore.title')}
      maxWidth={440}
      appearedByItself
      onBack="must-answer"
      actions={
        <>
          <WaitButton {...answer(false)} label={t('restore.reject')} busyLabel={t('restore.rejecting')} />
          <WaitButton {...answer(true)} kind="main" label={t('restore.accept')} busyLabel={t('restore.accepting')} />
        </>
      }
    >
      <p>{t('restore.intro')}</p>
      <dl className="ui-dialog-block grid grid-cols-[auto_1fr] gap-x-4 gap-y-1">
        {savedAt !== null && (
          <>
            <dt className="text-muted">{t('restore.savedAt')}</dt>
            <dd data-restore-saved-at="">{savedAt}</dd>
          </>
        )}
        {windows !== null && (
          <>
            <dt className="text-muted">{t('restore.windows')}</dt>
            <dd data-restore-windows="">{t('restore.count', { count: String(windows) })}</dd>
          </>
        )}
        {tabs !== null && (
          <>
            <dt className="text-muted">{t('restore.tabs')}</dt>
            <dd data-restore-tabs="">{t('restore.count', { count: String(tabs) })}</dd>
          </>
        )}
      </dl>
      <p data-restore-warning="">{warning}</p>
      {failed && (
        <p role="alert" style={{ color: 'var(--status-danger)' }}>
          {t('restore.answerFailed')}
        </p>
      )}
    </Dialog>
  )
}
