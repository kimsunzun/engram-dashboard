// ADR-0493: the one confirmation dialog of this frontend — a use gives only its text, its buttons (two, or three with an alternative;
//   one of them the default), whether the confirm button removes something, and an optional confirmation id. A new confirmation adds no
//   dialog or suppression code of its own.
// ★"Do not ask me again" is owned here★: with `hideId` the dialog shows the checkbox, and a confirm with it checked adds the id to the
//   shell's hidden set (`api/confirmHidden.ts`) and answers only once that save succeeded. ★A failed save shows in the dialog★ (failure
//   reporting rule a — the person who pressed waits there): it stays open with an alert line, and the person may confirm again (a new
//   try), uncheck the box and confirm without saving, or cancel. While the save is on its way no button or key answers.
//   A mounted dialog cannot skip itself without flashing, so the skip is at the call:
//   `useConfirm`'s `ask` answers "confirm" at once, with no dialog, for an id already hidden. A use that must always ask passes no id.
// ★On the shared dialog★ (`Dialog.tsx`): Esc cancels and a press on the backdrop does nothing (ADR-0518); the default button has the focus
//   when the dialog opens; Enter answers the focused button, or the default one when the focus is on no button. The confirm button is the main
//   one, red with `danger`; the alternative is the quiet link at the left (ui-rules R28).
// ★When a press counts is the shared modal's alone★ (ADR-0547): it holds one that follows another dialog, one nobody asked for
//   (`appearedByItself`) and a new `questionKey`. Such a one has the focus on its box, and Enter there answers nothing: no default button.
// ★`waiting`★: a host that keeps the dialog open while the act of an answer waits gives the act's lock group. Meanwhile the acting buttons
//   are off, Cancel says Close — it only closes the dialog, the act goes on — and is the only way out: Esc, and Enter anywhere but on
//   it, do nothing, so a stray key cannot hide the act's outcome. `notice` = that outcome, shown while the dialog stays open.
// ★Focus return on close stays with the host★ that opened it, as for every modal (`useDialogReturn.ts`) — `useConfirm` has it for its caller.
// ★Screen-only★: a confirmation is a prompt to the person and has no bus command of its own.
// ★Style = variables only (theme-compliant)★.
// ADR-0429 · ADR-0484

import { useCallback, useEffect, useId, useRef, useState, type ReactNode } from 'react'

import { hideConfirm, isConfirmHidden, type ConfirmId } from '../../api/confirmHidden'
import { t } from '../../i18n'
import { Button, TextLink } from './Button'
import { WaitLabel, type DaemonWait } from './daemonWait'
import { Dialog } from './Dialog'
import { Checkbox } from './Field'
import { useDialogReturn, type DialogReturn } from './useDialogReturn'

/** How the person answered: the confirm button, the optional alternative, or Cancel (Esc included). */
export type ConfirmAnswer = 'confirm' | 'alternative' | 'cancel'

interface ConfirmBase {
  /** Prefix of the test ids: `-overlay`, `-cancel`, `-alternative`, `-confirm`, `-hide` (the checkbox). */
  testId: string
  title: ReactNode
  /** What goes under the title — a line, or nodes such as a referrer list. */
  body?: ReactNode
  /** `DialogProps.maxWidth`, for buttons that need more than the default. */
  maxWidth?: number
  /** The confirmed act's outcome while the dialog stays open — a refusal, no answer (head). */
  notice?: ReactNode
  confirmLabel: string
  /** Absent = "Cancel". */
  cancelLabel?: string
  /** Confirming removes something: the confirm button is red. */
  danger?: boolean
  /** For a host that keeps the dialog mounted over several questions: what it asks now, a new value each time (`ModalProps.questionKey`). */
  questionKey?: string | number
  /** The confirm button and the alternative cannot be pressed for now; Cancel can, and keeps its meaning. */
  actingOff?: boolean
  /** The person did not open it (`ModalProps.appearedByItself`, head). */
  appearedByItself?: boolean
}

/** The alternative can be the default only when there is an alternative button. */
export type ConfirmOptions = ConfirmBase &
  (
    | {
        /** A third answer, apart from the two others. */
        alternativeLabel: string
        /** The button that has the focus at open and answers Enter when the focus is on no button; absent = Cancel. */
        defaultAnswer?: ConfirmAnswer
      }
    | { alternativeLabel?: undefined; defaultAnswer?: 'confirm' | 'cancel' }
  ) &
  // Not both: with a hide id the dialog answers once and closes, with `waiting` it stays open after the answer.
  (
    | {
        /** Shows "Do not ask me again"; checked on confirm, the id is added to the hidden set (head). */
        hideId?: ConfirmId
        waiting?: undefined
      }
    | {
        hideId?: undefined
        /**
         * The lock group the act of an answer waits on (head), held by the host so its outcome outlives the dialog; the confirm button
         * says `busyLabel` once the wait shows. A run of the alternative is tagged `'alternative'`: that button then shows the spinner
         * beside its own label instead.
         */
        waiting: { wait: DaemonWait; busyLabel: string }
      }
  )

export function ConfirmDialog({
  testId,
  title,
  body,
  maxWidth,
  notice,
  confirmLabel,
  cancelLabel,
  alternativeLabel,
  danger,
  defaultAnswer = 'cancel',
  hideId,
  questionKey,
  actingOff = false,
  appearedByItself,
  waiting,
  onAnswer,
}: ConfirmOptions & { onAnswer: (answer: ConfirmAnswer) => void }) {
  const busy = waiting?.wait.waiting === true
  const bodyId = useId()
  const defaultButton = useRef<HTMLButtonElement>(null)
  const [hideChecked, setHideChecked] = useState(false)
  const [saving, setSaving] = useState(false)
  const [saveFailed, setSaveFailed] = useState<string | null>(null)
  // A save that settles after the dialog is gone (its host withdrew it) answers nothing. Set in the body too: Strict Mode runs the
  //   cleanup and then the effect again on the same instance.
  const alive = useRef(true)
  useEffect(() => {
    alive.current = true
    return () => {
      alive.current = false
    }
  }, [])

  const answer = (choice: ConfirmAnswer) => {
    if (saving || ((busy || actingOff) && choice !== 'cancel')) return
    if (choice !== 'confirm' || hideId === undefined || !hideChecked) {
      onAnswer(choice)
      return
    }
    setSaving(true)
    setSaveFailed(null)
    hideConfirm(hideId).then(
      () => {
        if (alive.current) onAnswer('confirm')
      },
      (e: unknown) => {
        console.warn('[confirm] hideConfirm failed:', hideId, e)
        if (!alive.current) return
        setSaving(false)
        setSaveFailed(e instanceof Error ? e.message : String(e))
      },
    )
  }
  const alternativeWaits = waiting?.wait.tag === 'alternative'
  /** What every answer's button shares. */
  const button = (choice: ConfirmAnswer) => ({
    ref: choice === defaultAnswer ? defaultButton : undefined,
    testId: `${testId}-${choice}`,
    'data-answer': choice,
    disabled: saving || (choice !== 'cancel' && (busy || actingOff)),
    onClick: () => answer(choice),
  })

  return (
    <Dialog
      testId={`${testId}-overlay`}
      role="alertdialog"
      title={title}
      maxWidth={maxWidth}
      describedBy={body !== undefined ? bodyId : undefined}
      questionKey={questionKey}
      appearedByItself={appearedByItself}
      initialFocus={defaultButton}
      onEscape={() => {
        if (!busy) answer('cancel')
      }}
      onBack={busy ? 'must-answer' : () => answer('cancel')}
      onKeyDown={e => {
        if (e.key !== 'Enter') return
        // Prevented: the focused button's own Enter click would answer a second time.
        e.preventDefault()
        e.stopPropagation()
        const pressed = (e.target as HTMLElement).closest<HTMLElement>('[data-answer]')?.dataset.answer as ConfirmAnswer | undefined
        const choice = pressed ?? (appearedByItself ? undefined : defaultAnswer)
        if (choice !== undefined && (!busy || pressed === 'cancel')) answer(choice)
      }}
      actions={
        <>
          {alternativeLabel !== undefined && (
            <TextLink {...button('alternative')} aria-busy={busy && alternativeWaits}>
              {waiting && alternativeWaits ? <WaitLabel wait={waiting.wait} label={alternativeLabel} busyLabel={alternativeLabel} /> : alternativeLabel}
            </TextLink>
          )}
          <Button {...button('cancel')}>{busy ? t('confirm.close') : (cancelLabel ?? t('confirm.cancel'))}</Button>
          <Button {...button('confirm')} kind="main" danger={danger} aria-busy={busy && !alternativeWaits}>
            {waiting && !alternativeWaits ? <WaitLabel wait={waiting.wait} label={confirmLabel} busyLabel={waiting.busyLabel} /> : confirmLabel}
          </Button>
        </>
      }
    >
      {body !== undefined && <div id={bodyId}>{body}</div>}
      {notice !== undefined && <div>{notice}</div>}
      {hideId !== undefined && (
        <div>
          <Checkbox
            testId={`${testId}-hide`}
            checked={hideChecked}
            // Fixed while the save is on its way: the save already carries the checked choice.
            disabled={saving}
            onChange={checked => {
              setHideChecked(checked)
              setSaveFailed(null)
            }}
          >
            {t('confirm.doNotAskAgain')}
          </Checkbox>
        </div>
      )}
      {saveFailed !== null && (
        <div role="alert" data-testid={`${testId}-hide-failed`} style={{ color: 'var(--status-danger)' }}>
          {t('confirm.hideFailed', { error: saveFailed })}
        </div>
      )}
    </Dialog>
  )
}

/**
 * "Ask with this id": `ask(options)` shows the dialog and resolves with the answer — at once with "confirm", and no dialog, when
 * `options.hideId` is in the hidden set this window has received. The caller renders `dialog` among its own content; `returning` = where the
 * focus goes after it when what had it has gone.
 * ★Every ask settles★: a new ask while one is open settles the open one as "cancel" and shows a fresh dialog (its own checkbox), and so does the host unmounting.
 */
export function useConfirm(returning?: DialogReturn): { ask: (options: ConfirmOptions) => Promise<ConfirmAnswer>; dialog: ReactNode } {
  const [asking, setAsking] = useState<{ options: ConfirmOptions; key: number } | null>(null)
  // The open ask and its request key — a dialog answers only for its own key, so one still on screen before its replacement renders
  //   cannot settle the newer ask.
  const pending = useRef<{ key: number; resolve: (answer: ConfirmAnswer) => void } | null>(null)
  const asks = useRef(0)
  useDialogReturn(asking !== null, returning)
  const settle = useCallback((answer: ConfirmAnswer) => {
    const open = pending.current
    pending.current = null
    open?.resolve(answer)
  }, [])
  // The host going away settles the open ask and drops its dialog with it — Strict Mode's re-run keeps the state, and a dialog left
  //   without its ask would refuse every answer.
  useEffect(
    () => () => {
      settle('cancel')
      setAsking(null)
    },
    [settle],
  )
  const ask = useCallback(
    (options: ConfirmOptions) => {
      if (options.hideId !== undefined && isConfirmHidden(options.hideId)) return Promise.resolve<ConfirmAnswer>('confirm')
      settle('cancel')
      return new Promise<ConfirmAnswer>(resolve => {
        asks.current += 1
        const key = asks.current
        pending.current = { key, resolve }
        setAsking({ options, key })
      })
    },
    [settle],
  )
  const dialog =
    asking === null ? null : (
      <ConfirmDialog
        key={asking.key}
        {...asking.options}
        onAnswer={answer => {
          const key = asking.key
          if (pending.current?.key !== key) return
          setAsking(current => (current?.key === key ? null : current))
          settle(answer)
        }}
      />
    )
  return { ask, dialog }
}
