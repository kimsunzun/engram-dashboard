// The PC connection tab's dialog parts: the plain button and the labelled field of the add and edit dialogs; the leave prompt
//   (`../LeavePrompt.tsx`) uses the button too. The tab's confirms (a new ID key, removing a PC) are the shared
//   `components/ui/ConfirmDialog.tsx`.

import { useContext, type ReactNode, type Ref } from 'react'

import { PressHoldContext } from '../../../components/ui/pressHold'
import { muted } from './peerUi'

/** The plain button of a dialog — the dismiss button (Close, Cancel). */
export function PlainButton({
  onClick,
  children,
  off,
  testId,
  buttonRef,
}: {
  onClick: () => void
  children: ReactNode
  off?: boolean
  testId?: string
  buttonRef?: Ref<HTMLButtonElement>
}) {
  const looksOff = useContext(PressHoldContext) || off
  return (
    <button
      ref={buttonRef}
      type="button"
      aria-disabled={looksOff || undefined}
      data-testid={testId}
      onClick={() => {
        if (!off) onClick()
      }}
      style={{
        background: 'var(--bg)',
        color: 'var(--text)',
        border: '1px solid var(--border)',
        borderStyle: looksOff ? 'dashed' : 'solid',
        borderRadius: 4,
        padding: '1px 8px',
        fontSize: 12,
        cursor: looksOff ? 'default' : 'pointer',
        opacity: looksOff ? 0.45 : undefined,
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
