// "Restore the previous screen?" after an abnormal exit — a modal for the main window only (TRD S21-storage §6-7).
// ★While up, main cannot be used★ except for its title row — moving, minimizing, maximizing and hiding main answer nothing, and the question is there when it comes back (ADR-0540). The shared `Modal` holds all the locks from the commit that draws the question: the rest of the window inert (modal stack), Tab kept inside, the shortcut dispatcher stopped (N4); this component moves the focus inside. The dispatcher lets edit targets (xterm · chat input) pass, so stopping it alone does not block typing beneath — the locks are one set. On the modal stack (a portal to the document body — ADR-0429) the approval popup and it stack: the newer one is on top and the other goes inert beneath it.
// ADR-0484: ★a guarded modal★ — for 1 s after it appears, the window comes to the front or becomes visible, or the modal above it closes, its buttons do nothing (it appears at startup, under a click aimed at something else). Esc and a press outside the box never close it.
// ★Closing is decided by state★, not by a button press: when the state pulled again after the answer or `restore:changed` (including an answer sent over the bus) is no longer `awaiting`, `AppLayout` withdraws this. On failure it stays `awaiting` so it can be answered again.
// ★Only the human UI is blocked★ — other windows (tree · popout) and LLM bus commands are not.
// ★What it shows is only what the bus `restore.status` carries★ — save time · number of windows · number of tabs.

import { useEffect, useId, useRef, useState } from 'react'

import type { RestoreView } from '../../api/restoreClient'
import { tagged, useDaemonWait, WaitLabel } from '../ui/daemonWait'
import { Modal } from '../ui/Modal'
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

const BUTTON =
  'rounded border border-border bg-surface px-3 py-1 hover:bg-background disabled:cursor-default disabled:opacity-50'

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
  const dialogRef = useRef<HTMLDivElement>(null)
  const acceptRef = useRef<HTMLButtonElement>(null)
  const titleId = useId()
  const descId = useId()

  // When the answer ends and the buttons come alive, and on each attention event of the guard (the approval popup above closed — a focus tried while it was inert failed), bring focus in if it is outside (body · where a disabled button dropped it) and the dialog can take input. Prefer the less destructive "restore previous screen" so a single Enter is not an irreversible refusal.
  const focusIn = (): void => {
    const dialog = dialogRef.current
    if (wait.waiting || dialog === null || dialog.contains(document.activeElement) || dialog.closest('[inert]') !== null) return
    acceptRef.current?.focus()
  }
  useEffect(focusIn, [wait.waiting]) // eslint-disable-line react-hooks/exhaustive-deps

  // Make sure pressing outside a button does not drop focus to body or take it to the box — on the whole box, its padding included.
  useEffect(() => {
    const dialog = dialogRef.current
    const keep = (e: MouseEvent): void => {
      if (!(e.target as Element).closest('button')) e.preventDefault()
    }
    dialog?.addEventListener('mousedown', keep)
    return () => dialog?.removeEventListener('mousedown', keep)
  }, [])

  const answer = (accept: boolean): void => {
    setFailed(false)
    void wait.run(() => tagged('restoreAnswer', () => onAnswer(accept)), accept ? 'accept' : 'reject').then(result => {
      if ('failed' in result || 'noAnswer' in result) setFailed(true)
    })
  }

  const { windows, tabs } = status
  const savedAt = status.saved_at_ms === null ? null : formatSavedAt(status.saved_at_ms)
  // `null` does not come while asking — if it does, put it on the "deletes · cannot be undone" side; saying it stays and then deleting is worse than the opposite.
  const warning = status.durable === false ? t('restore.rejectWarningNotSaving') : t('restore.rejectWarning')

  return (
    <Modal
      testId="restore-overlay"
      role="alertdialog"
      labelledBy={titleId}
      describedBy={descId}
      maxWidth={448}
      fill
      boxRef={dialogRef}
      initialFocus={acceptRef}
      guard
      onAttention={focusIn}
    >
      <div className="flex flex-col gap-3 text-sm text-foreground">
        <h2 id={titleId} className="text-base font-semibold">
          {t('restore.title')}
        </h2>
        <p id={descId}>{t('restore.intro')}</p>
        <dl className="grid grid-cols-[auto_1fr] gap-x-4 gap-y-1">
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
        <p data-restore-warning="" className="text-muted">
          {warning}
        </p>
        {failed && (
          <p role="alert" style={{ color: 'var(--status-danger)' }}>
            {t('restore.answerFailed')}
          </p>
        )}
        <div className="flex items-center justify-end gap-2">
          <button ref={acceptRef} type="button" className={BUTTON} disabled={wait.waiting} onClick={() => answer(true)}>
            <WaitLabel wait={wait} tag="accept" label={t('restore.accept')} busyLabel={t('restore.accepting')} />
          </button>
          <button type="button" className={BUTTON} disabled={wait.waiting} onClick={() => answer(false)}>
            <WaitLabel wait={wait} tag="reject" label={t('restore.reject')} busyLabel={t('restore.rejecting')} />
          </button>
        </div>
      </div>
    </Modal>
  )
}
