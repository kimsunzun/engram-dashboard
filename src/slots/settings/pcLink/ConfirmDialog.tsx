// The PC connection tab's dialog parts on the shared modal (`components/ui/Modal.tsx`, guard off — ADR-0484): the confirm of an act that
//   cannot be taken back (a new ID key, removing a PC), the plain button and the labelled field of the add and edit dialogs. Each dialog
//   keeps its own per-button holds (`useHold` + the click-time move stamp in `peerUi.tsx`).

import { useContext, useEffect, useId, useRef, useState, type ReactNode, type Ref } from 'react'

import { WaitLabel, type DaemonWait } from '../../../components/ui/daemonWait'
import { Modal } from '../../../components/ui/Modal'
import { t } from '../../../i18n'
import { Btn, HOLD_MS, MoveClockContext, muted, NoticeLine, useGeometry, useHold, type MoveClock, type Notice } from './peerUi'

/**
 * The plain button of a dialog — the default answer of a confirm, the dismiss button of the others. `guarded` = a press within
 * [`HOLD_MS`] of the last move ([`MoveClock`]) is refused, as [`Btn`]'s.
 */
export function PlainButton({
  onClick,
  children,
  off,
  guarded,
  testId,
  buttonRef,
}: {
  onClick: () => void
  children: ReactNode
  off?: boolean
  guarded?: boolean
  testId?: string
  buttonRef?: Ref<HTMLButtonElement>
}) {
  const clock = useContext(MoveClockContext)
  return (
    <button
      ref={buttonRef}
      type="button"
      aria-disabled={off || undefined}
      data-testid={testId}
      onClick={() => {
        if (off) return
        if (guarded && performance.now() - clock.last < HOLD_MS) return
        onClick()
      }}
      style={{
        background: 'var(--bg)',
        color: 'var(--text)',
        border: '1px solid var(--border)',
        borderStyle: off ? 'dashed' : 'solid',
        borderRadius: 4,
        padding: '1px 8px',
        fontSize: 12,
        cursor: off ? 'not-allowed' : 'pointer',
        opacity: off ? 0.45 : undefined,
      }}
    >
      {children}
    </button>
  )
}

/**
 * A confirm of an act that cannot be taken back (a new ID key, removing a PC). ★The default is Cancel★: it has the focus when the
 * dialog opens, and Enter cancels unless the focus is on the confirm button (then the button's own press acts); Esc cancels, a press
 * on the backdrop does nothing (`Modal`). The confirm button is held for HOLD_MS after the dialog appears (a double click on what
 * opened it must not land on it), after anything moves it (`useGeometry`, the window brought to the front included) and after it is
 * on top again. ★While the confirmed act waits★ (`waiting`) only Close closes it — Esc and Enter anywhere but on Close do nothing, so
 * a stray key cannot hide the act's outcome from the caller's confirm.
 */
export function ConfirmDialog({
  testId,
  title,
  line,
  notice,
  confirmLabel,
  onCancel,
  onConfirm,
  waiting,
}: {
  /** Prefix of the test ids: `-overlay`, `-cancel`, `-confirm`. */
  testId: string
  title: ReactNode
  line?: ReactNode
  /** The confirmed act's outcome while the dialog stays open — a refusal, no answer. */
  notice?: Notice
  confirmLabel: string
  onCancel: () => void
  onConfirm: () => void
  /**
   * The lock group the confirmed act waits on, held by the caller so its outcome outlives the dialog: the confirm button is off while
   * it waits and says `busyLabel` once it shows; Cancel says Close meanwhile and is the only way out.
   */
  waiting?: { wait: DaemonWait; busyLabel: string }
}) {
  const busy = waiting?.wait.waiting === true
  const cancel = useRef<HTMLButtonElement>(null)
  const titleId = useId()
  const descId = useId()
  // Its own clock, stamped by what moves this dialog: its box resized or scrolled, the window resized, brought to the front or shown
  //   again (`useGeometry` — the click that brings the window forward must not land on the confirm button), and on top again.
  const moveClock = useRef<MoveClock>({ last: -Infinity }).current
  const box = useRef<HTMLDivElement>(null)
  const scroller = useRef<HTMLDivElement>(null)
  const geometry = useGeometry(box, scroller, moveClock)
  const [onTop, setOnTop] = useState(0)
  const held = useHold(`open|${geometry}|${onTop}`, moveClock)
  useEffect(() => {
    cancel.current?.focus()
  }, [])
  return (
    <Modal
      testId={`${testId}-overlay`}
      role="alertdialog"
      labelledBy={titleId}
      describedBy={line !== undefined ? descId : undefined}
      boxRef={scroller}
      onTopAgain={() => {
        moveClock.last = performance.now()
        setOnTop(n => n + 1)
      }}
      onKeyDown={e => {
        const on = (e.target as HTMLElement).dataset.testid
        if (e.key === 'Escape' || (e.key === 'Enter' && on !== `${testId}-confirm`)) {
          e.preventDefault()
          e.stopPropagation()
          if (!busy || (e.key === 'Enter' && on === `${testId}-cancel`)) onCancel()
        }
      }}
    >
      <div ref={box}>
        <h2 id={titleId} style={{ fontSize: 13, margin: '0 0 8px' }}>
          {title}
        </h2>
        {line !== undefined && (
          <p id={descId} style={{ margin: '0 0 12px' }}>
            {line}
          </p>
        )}
        {notice !== undefined && (
          <div style={{ margin: '0 0 12px' }}>
            <NoticeLine notice={notice} />
          </div>
        )}
        <div style={{ display: 'flex', flexWrap: 'wrap', justifyContent: 'flex-end', gap: 6 }}>
          <PlainButton buttonRef={cancel} testId={`${testId}-cancel`} onClick={onCancel}>
            {/* Once the act is sent, this button only closes the dialog — the act goes on. */}
            {busy ? t('pcLink.close') : t('peers.cancel')}
          </PlainButton>
          <MoveClockContext.Provider value={moveClock}>
            <Btn guarded off={held || busy} testId={`${testId}-confirm`} onClick={onConfirm}>
              <span style={{ color: 'var(--status-danger)' }}>
                {waiting ? <WaitLabel wait={waiting.wait} label={confirmLabel} busyLabel={waiting.busyLabel} /> : confirmLabel}
              </span>
            </Btn>
          </MoveClockContext.Provider>
        </div>
      </div>
    </Modal>
  )
}

/** A labelled field of a dialog form: the label above its control and the lines that belong to it (hint, error) below. */
export function DialogField({ label, inputId, children }: { label: string; inputId: string; children: ReactNode }) {
  return (
    <div style={{ display: 'flex', flexDirection: 'column', gap: 2, margin: '0 0 8px' }}>
      <label htmlFor={inputId} style={muted}>
        {label}
      </label>
      {children}
    </div>
  )
}
