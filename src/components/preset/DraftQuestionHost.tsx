// This window's close question (`draftClose.ts`) — "Save changes to <name>?" [Save] [Don't save] [Cancel] on the shared
//   confirmation dialog, with [Save] the default (Enter). It stays up until the close has settled, with the dialog's waiting look.
//   Mounted once per tab window.
// ADR-0338 decision 10

import { useEffect } from 'react'

import { t } from '../../i18n'
import { ConfirmDialog } from '../ui/ConfirmDialog'
import { useDaemonWait } from '../ui/daemonWait'
import { useDialogReturn } from '../ui/useDialogReturn'
import { giveUpClose, useDraftQuestion, type DraftQuestion } from './draftClose'

export default function DraftQuestionHost() {
  const question = useDraftQuestion()
  useEffect(() => giveUpClose, [])
  useDialogReturn(question !== null)
  // Keyed by draft: a save still out when its close was given up holds nothing of the next question, and the next draft is a new question
  //   (ADR-0547) — the line why an answer did not go through is not one.
  return question === null ? null : <Question key={question.key} question={question} />
}

function Question({ question }: { question: DraftQuestion }) {
  // ADR-0607 decision 6: in an open dialog the failure stays in the dialog — `question.failure`, which says what the save came to.
  const wait = useDaemonWait({ saidBy: 'here' })
  return (
    <ConfirmDialog
      testId="draft-close"
      title={t('presetDrafts.closeTitle', { name: question.name })}
      body={question.failure === null ? undefined : <span role="alert">{question.failure}</span>}
      confirmLabel={t('presetDrafts.closeSave')}
      alternativeLabel={t('presetDrafts.closeDontSave')}
      defaultAnswer="confirm"
      // The save is done while the close command is out: the spinner stays, "Saving…" does not.
      waiting={{ wait, busyLabel: question.closing ? t('presetDrafts.closeSave') : t('presetEditor.saving') }}
      onAnswer={answer => {
        if (answer === 'cancel') question.cancel()
        else void wait.run(() => question.carryOut(answer === 'confirm' ? 'save' : 'discard'), answer)
      }}
    />
  )
}
