// The name prompt of "Add folder…" and "Rename…" on a mount: one name field (required — no name is derived from the folder, PRD R9),
//   the folder it is for when there is one, Cancel and the acting button. A failure shows in the prompt and keeps it open (failure
//   reporting rule a); while the command is on its way nothing dismisses it.
// ★One dialog at a time★ (ADR-0518 decision 2): while a question of the command is open the host passes `away` — the prompt is off the
//   screen and keeps the typed name, and is back for the answer: cancelled, still running, or failed.

import { useId, useRef, useState } from 'react'

import { t } from '../../../i18n'
import { Button } from '../../../components/ui/Button'
import { Dialog } from '../../../components/ui/Dialog'
import { TextField } from '../../../components/ui/Field'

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

export function MountNamePrompt({ testId, title, folder, initialName, confirmLabel, away, onSubmit, onClose }: MountNamePromptProps) {
  const formId = useId()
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
    <Dialog
      testId={`${testId}-overlay`}
      title={title}
      initialFocus={field}
      onEscape={busy ? undefined : onClose}
      onBack={busy ? 'must-answer' : onClose}
      actions={
        <>
          <Button testId={`${testId}-cancel`} disabled={busy} onClick={onClose}>
            {t('confirm.cancel')}
          </Button>
          {/* Outside the form's own element, so tied to it by id: Enter in the field still presses it. */}
          <Button type="submit" form={formId} kind="main" testId={`${testId}-confirm`} busy={busy} disabled={!canSubmit}>
            {confirmLabel}
          </Button>
        </>
      }
    >
      <form
        id={formId}
        onSubmit={e => {
          e.preventDefault()
          void submit()
        }}
      >
        {folder !== undefined && <div data-testid={`${testId}-folder`}>{folder}</div>}
        <TextField
          ref={field}
          label={t('libraryMount.name')}
          testId={`${testId}-name`}
          value={name}
          readOnly={busy}
          error={failure}
          onChange={e => {
            setName(e.target.value)
            setFailure(null)
          }}
        />
      </form>
    </Dialog>
  )
}
