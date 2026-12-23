// The PC connection tab's dialog parts: the plain button and the labelled field of the add and edit dialogs; the leave prompt
//   (`../LeavePrompt.tsx`) uses the button too. The tab's confirms (a new ID key, removing a PC) are the shared
//   `components/ui/ConfirmDialog.tsx`.

import { useContext, type ReactNode, type Ref } from 'react'

import { HOLD_MS, MoveClockContext, muted } from './peerUi'

/**
 * The plain button of a dialog — the dismiss button (Close, Cancel). `guarded` = a press within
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
