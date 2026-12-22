// This window's close question (`draftClose.ts`) — "Save changes to <name>?" [Save] [Don't save] [Cancel] on the shared
//   confirmation dialog, with [Save] the default (Enter). It stays up while the answer is carried out, with the dialog's waiting look.
//   Mounted once per tab window.
// ADR-0338 decision 10

import { t } from '../../i18n'
import { ConfirmDialog } from '../ui/ConfirmDialog'
import { useDaemonWait } from '../ui/daemonWait'
import { useDraftQuestion, type DraftQuestion } from './draftClose'

export default function DraftQuestionHost() {
  const question = useDraftQuestion()
  // Keyed by draft: a save still out when its close was given up holds nothing of the next question.
  return question === null ? null : <Question key={question.key} question={question} />
}

function Question({ question }: { question: DraftQuestion }) {
  const wait = useDaemonWait()
  return (
    <ConfirmDialog
      testId="draft-close"
      question={question.asks}
      title={t('presetDrafts.closeTitle', { name: question.name })}
      body={question.failure === null ? undefined : <span role="alert">{question.failure}</span>}
      confirmLabel={t('presetDrafts.closeSave')}
      alternativeLabel={t('presetDrafts.closeDontSave')}
      defaultAnswer="confirm"
      waiting={{ wait, busyLabel: t('presetEditor.saving') }}
      onAnswer={answer => {
        if (answer === 'cancel') question.cancel()
        else void wait.run(() => question.carryOut(answer === 'confirm' ? 'save' : 'discard'), answer)
      }}
    />
  )
}
