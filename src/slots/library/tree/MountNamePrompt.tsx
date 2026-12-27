// The name prompt of "Add folder…" and "Rename…" on a mount: one name field (required — no name is derived from the folder, PRD R9),
//   the folder it is for when there is one, Cancel and the acting button. A failure shows in the prompt and keeps it open (failure
//   reporting rule a); while the command is on its way nothing dismisses it.
// ★One dialog at a time★ (ADR-0518 decision 2): while a question of the command is open the host passes `away` — the prompt is off the
//   screen and keeps the typed name, and is back for the answer: cancelled, still running, or failed.

import { useId, useRef, useState } from 'react'

import { t } from '../../../i18n'
import { Modal } from '../../../components/ui/Modal'

export interface MountNamePromptProps {
  testId: string
  title: string
  /** The folder the mount will point at, shown under the title. */
  folder?: string
  initialName: string
  confirmLabel: string
  /** Not drawn: another dialog of this submit is open (head). */
  away: boolean
  /**
   * Runs the command with the typed name (trimmed). Resolves `true` = done, the prompt closes; `false` = stays open (the person
   * cancelled a step inside). Rejects with the line to show.
   */
  onSubmit: (name: string) => Promise<boolean>
  onClose: () => void
}

const BUTTON = {
  background: 'var(--bg)',
  color: 'var(--text)',
  border: '1px solid var(--border)',
  borderRadius: 4,
  padding: '4px 12px',
  fontSize: 12,
} as const

export function MountNamePrompt({ testId, title, folder, initialName, confirmLabel, away, onSubmit, onClose }: MountNamePromptProps) {
  const titleId = useId()
  const inputId = useId()
  const field = useRef<HTMLInputElement>(null)
  const [name, setName] = useState(initialName)
  const [busy, setBusy] = useState(false)
  const [failure, setFailure] = useState<string | null>(null)
  const trimmed = name.trim()
  const canSubmit = !busy && trimmed !== ''

  const submit = async () => {
    if (!canSubmit) return
    setBusy(true)
    setFailure(null)
    let done = false
    try {
      done = await onSubmit(trimmed)
    } catch (e) {
      setFailure(e instanceof Error ? e.message : String(e))
    }
    setBusy(false)
    if (done) onClose()
  }

  if (away) return null
  return (
    <Modal
      testId={`${testId}-overlay`}
      labelledBy={titleId}
      maxWidth={420}
      fill
      initialFocus={field}
      onEscape={busy ? undefined : onClose}
    >
      <form
        onSubmit={e => {
          e.preventDefault()
          void submit()
        }}
      >
        <h2 id={titleId} style={{ fontSize: 13, margin: '0 0 8px' }}>
          {title}
        </h2>
        {folder !== undefined && (
          <div data-testid={`${testId}-folder`} style={{ margin: '0 0 8px', color: 'var(--text-muted)', overflowWrap: 'anywhere' }}>
            {folder}
          </div>
        )}
        <label htmlFor={inputId} style={{ display: 'block', margin: '0 0 4px' }}>
          {t('libraryMount.name')}
        </label>
        <input
          ref={field}
          id={inputId}
          data-testid={`${testId}-name`}
          value={name}
          readOnly={busy}
          onChange={e => {
            setName(e.target.value)
            setFailure(null)
          }}
          style={{ ...BUTTON, width: '100%', boxSizing: 'border-box', margin: '0 0 8px' }}
        />
        {failure !== null && (
          <div role="alert" data-testid={`${testId}-failed`} style={{ color: 'var(--status-danger)', margin: '0 0 8px' }}>
            {failure}
          </div>
        )}
        <div style={{ display: 'flex', justifyContent: 'flex-end', gap: 6 }}>
          <button type="button" data-testid={`${testId}-cancel`} disabled={busy} onClick={onClose} style={BUTTON}>
            {t('confirm.cancel')}
          </button>
          <button
            type="submit"
            data-testid={`${testId}-confirm`}
            disabled={!canSubmit}
            style={{ ...BUTTON, background: 'var(--accent)', color: 'var(--bg)', opacity: canSubmit ? 1 : 0.45 }}
          >
            {confirmLabel}
          </button>
        </div>
      </form>
    </Modal>
  )
}
