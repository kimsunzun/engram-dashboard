// ADR-0493: the one confirmation dialog of this frontend — a use gives only its text, its buttons (two, or three with an alternative;
//   one of them the default), whether the confirm button reads as dangerous, whether the acting buttons wait out the move hold, and an
//   optional confirmation id. A new confirmation adds no dialog, suppression or hold code of its own.
// ★"Do not ask me again" is owned here★: with `hideId` the dialog shows the checkbox, and a confirm with it checked adds the id to the
//   shell's hidden set (`api/confirmHidden.ts`) and answers only once that save succeeded. ★A failed save shows in the dialog★ (failure
//   reporting rule a — the person who pressed waits there): it stays open with an alert line, and the person may confirm again (a new
//   try), uncheck the box and confirm without saving, or cancel. While the save is on its way no button or key answers.
//   A mounted dialog cannot skip itself without flashing, so the skip is at the call:
//   `useConfirm`'s `ask` answers "confirm" at once, with no dialog, for an id already hidden. A use that must always ask passes no id.
// ★On the shared modal★ (`Modal.tsx`, guard off — ADR-0484): Esc cancels and a press on the backdrop does nothing (ADR-0518); the
//   default button has the focus when the dialog opens; Enter answers the focused button, or the default one when the focus is on no
//   button.
// ★`waiting`★: a host that keeps the dialog open while the act of an answer waits gives the act's lock group. Meanwhile the acting buttons
//   are off, Cancel says Close — it only closes the dialog, the act goes on — and is the only way out: Esc, and Enter anywhere but on
//   it, do nothing, so a stray key cannot hide the act's outcome. `notice` = that outcome, shown while the dialog stays open.
// ★`hold`★: the acting buttons (confirm, alternative) are held for MODAL_GUARD_MS after the dialog appears, after anything moves it
//   (`useGeometry`, the window brought to the front included) and after it is on top again (`moveHold.ts`), so a double click on what
//   opened it cannot land on them. Cancel is never held.
// ★A dialog that follows another is held without `hold`★ (`moveHold.ts` `useFollowsModal`): one that comes up right after, or over,
//   another modal of this window, one on top again, and a mounted one whose `question` changed — the second click of a double click
//   on the answer before must not answer it unread. A dialog that comes up on its own is not held.
// ★Focus return on close stays with the host★ that opened it, as for every modal.
// ★Screen-only★: a confirmation is a prompt to the person and has no bus command of its own.
// ★Style = variables only (theme-compliant)★.
// ADR-0429 · ADR-0484

import { useCallback, useEffect, useId, useRef, useState, type ReactNode, type Ref } from 'react'

import { hideConfirm, isConfirmHidden, type ConfirmId } from '../../api/confirmHidden'
import { t } from '../../i18n'
import { WaitLabel, type DaemonWait } from './daemonWait'
import { Modal, MODAL_GUARD_MS } from './Modal'
import { useFollowsModal, useGeometry, useHold, type MoveClock } from './moveHold'

/** How the person answered: the confirm button, the optional alternative, or Cancel (Esc included). */
export type ConfirmAnswer = 'confirm' | 'alternative' | 'cancel'

interface ConfirmBase {
  /** Prefix of the test ids: `-overlay`, `-cancel`, `-alternative`, `-confirm`, `-hide` (the checkbox). */
  testId: string
  title: ReactNode
  /** What goes under the title — a line, or nodes such as a referrer list. */
  body?: ReactNode
  /** The confirmed act's outcome while the dialog stays open — a refusal, no answer (head). */
  notice?: ReactNode
  confirmLabel: string
  /** Absent = "Cancel". */
  cancelLabel?: string
  /** The confirm button's label in the danger color. */
  danger?: boolean
  /** Holds the acting buttons after the dialog appears, moves or is on top again (head). */
  hold?: boolean
  /** For a host that keeps the dialog mounted over several questions: what it asks now, a new value each time (head). */
  question?: string | number
}

/** The alternative can be the default only when there is an alternative button. */
export type ConfirmOptions = ConfirmBase &
  (
    | {
        /** A third button between Cancel and the confirm button. */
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
  notice,
  confirmLabel,
  cancelLabel,
  alternativeLabel,
  danger,
  defaultAnswer = 'cancel',
  hideId,
  hold = false,
  question,
  waiting,
  onAnswer,
}: ConfirmOptions & { onAnswer: (answer: ConfirmAnswer) => void }) {
  const busy = waiting?.wait.waiting === true
  const titleId = useId()
  const bodyId = useId()
  const defaultButton = useRef<HTMLButtonElement>(null)
  const moveClock = useRef<MoveClock>({ last: -Infinity }).current
  const box = useRef<HTMLDivElement>(null)
  const scroller = useRef<HTMLDivElement>(null)
  const geometry = useGeometry(box, scroller, moveClock)
  const [onTop, setOnTop] = useState(0)
  const [follows, followsAgain] = useFollowsModal(question)
  const holds = hold || follows
  const held = useHold(`open|${question ?? ''}|${geometry}|${onTop}`, moveClock) && holds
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
    if (saving || (busy && choice !== 'cancel')) return
    // Checked at press time too: a move stamps the clock before React re-renders the held look.
    if (choice !== 'cancel' && holds && (held || performance.now() - moveClock.last < MODAL_GUARD_MS)) return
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
  const button = (choice: ConfirmAnswer, label: ReactNode) => (
    <DialogButton
      key={choice}
      choice={choice}
      testId={`${testId}-${choice}`}
      buttonRef={choice === defaultAnswer ? defaultButton : undefined}
      plain={choice === 'cancel'}
      off={saving || (choice !== 'cancel' && (held || busy))}
      danger={choice === 'confirm' && danger === true}
      onPress={() => answer(choice)}
    >
      {label}
    </DialogButton>
  )

  return (
    <Modal
      testId={`${testId}-overlay`}
      role="alertdialog"
      labelledBy={titleId}
      describedBy={body !== undefined ? bodyId : undefined}
      boxRef={scroller}
      initialFocus={defaultButton}
      onEscape={() => {
        if (!busy) answer('cancel')
      }}
      onTopAgain={() => {
        moveClock.last = performance.now()
        setOnTop(n => n + 1)
        followsAgain()
      }}
      onKeyDown={e => {
        if (e.key !== 'Enter') return
        // Prevented: the focused button's own Enter click would answer a second time.
        e.preventDefault()
        e.stopPropagation()
        const pressed = (e.target as HTMLElement).closest<HTMLElement>('[data-answer]')?.dataset.answer as ConfirmAnswer | undefined
        if (!busy || pressed === 'cancel') answer(pressed ?? defaultAnswer)
      }}
    >
      <div ref={box}>
        <h2 id={titleId} style={{ fontSize: 13, margin: '0 0 8px' }}>
          {title}
        </h2>
        {body !== undefined && (
          <div id={bodyId} style={{ margin: '0 0 12px' }}>
            {body}
          </div>
        )}
        {notice !== undefined && <div style={{ margin: '0 0 12px' }}>{notice}</div>}
        {hideId !== undefined && (
          <label style={{ display: 'flex', alignItems: 'center', gap: 6, margin: '0 0 12px' }}>
            <input
              type="checkbox"
              data-testid={`${testId}-hide`}
              checked={hideChecked}
              // Fixed while the save is on its way (the save already carries the checked choice) — `aria-disabled`, not `disabled`: a
              //   focused box that becomes `disabled` drops the focus to the body, where Esc and Enter miss the dialog.
              aria-disabled={saving || undefined}
              onChange={e => {
                if (saving) return
                setHideChecked(e.target.checked)
                setSaveFailed(null)
              }}
            />
            {t('confirm.doNotAskAgain')}
          </label>
        )}
        {saveFailed !== null && (
          <div role="alert" data-testid={`${testId}-hide-failed`} style={{ color: 'var(--status-danger)', margin: '0 0 12px' }}>
            {t('confirm.hideFailed', { error: saveFailed })}
          </div>
        )}
        <div style={{ display: 'flex', flexWrap: 'wrap', justifyContent: 'flex-end', gap: 6 }}>
          {button('cancel', busy ? t('confirm.close') : (cancelLabel ?? t('confirm.cancel')))}
          {alternativeLabel !== undefined &&
            button(
              'alternative',
              waiting && alternativeWaits ? <WaitLabel wait={waiting.wait} label={alternativeLabel} busyLabel={alternativeLabel} /> : alternativeLabel,
            )}
          {button(
            'confirm',
            waiting && !alternativeWaits ? <WaitLabel wait={waiting.wait} label={confirmLabel} busyLabel={waiting.busyLabel} /> : confirmLabel,
          )}
        </div>
      </div>
    </Modal>
  )
}

/**
 * ★`aria-disabled`, not `disabled`★ — a focused button that becomes held keeps the focus (`disabled` drops it to the body); the press
 * is refused by the dialog. `plain` = Cancel's look.
 */
function DialogButton({
  choice,
  testId,
  buttonRef,
  plain,
  off,
  danger,
  onPress,
  children,
}: {
  choice: ConfirmAnswer
  testId: string
  buttonRef?: Ref<HTMLButtonElement>
  plain: boolean
  off: boolean
  danger: boolean
  onPress: () => void
  children: ReactNode
}) {
  return (
    <button
      ref={buttonRef}
      type="button"
      data-answer={choice}
      data-testid={testId}
      aria-disabled={off || undefined}
      onClick={onPress}
      style={{
        background: plain ? 'var(--bg)' : 'var(--button-bg-raised)',
        color: danger ? 'var(--status-danger)' : 'var(--text)',
        border: '1px solid var(--button-border-raised)',
        borderStyle: off ? 'dashed' : 'solid',
        borderRadius: 4,
        padding: '1px 8px',
        fontFamily: 'var(--font-ui)',
        fontSize: 12,
        cursor: off ? 'default' : 'pointer',
        opacity: off ? 0.45 : undefined,
      }}
    >
      {children}
    </button>
  )
}

/**
 * "Ask with this id": `ask(options)` shows the dialog and resolves with the answer — at once with "confirm", and no dialog, when
 * `options.hideId` is in the hidden set this window has received. The caller renders `dialog` among its own content.
 * ★Every ask settles★: a new ask while one is open settles the open one as "cancel" and shows a fresh dialog (its own checkbox and
 * hold), and so does the host unmounting.
 */
export function useConfirm(): { ask: (options: ConfirmOptions) => Promise<ConfirmAnswer>; dialog: ReactNode } {
  const [asking, setAsking] = useState<{ options: ConfirmOptions; key: number } | null>(null)
  // The open ask and its request key — a dialog answers only for its own key, so one still on screen before its replacement renders
  //   cannot settle the newer ask.
  const pending = useRef<{ key: number; resolve: (answer: ConfirmAnswer) => void } | null>(null)
  const asks = useRef(0)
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
