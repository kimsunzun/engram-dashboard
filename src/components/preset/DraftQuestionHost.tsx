// This window's close question (`draftClose.ts`) — "Save changes to <name>?" [Save] [Don't save] [Cancel] on the shared
//   confirmation dialog, with [Save] the default (Enter). Mounted once per tab window.
// ADR-0338 decision 10

import { t } from '../../i18n'
import { ConfirmDialog } from '../ui/ConfirmDialog'
import { useDraftQuestion } from './draftClose'

export default function DraftQuestionHost() {
  const question = useDraftQuestion()
  if (question === null) return null
  return (
    <ConfirmDialog
      key={question.key}
      testId="draft-close"
      title={t('presetDrafts.closeTitle', { name: question.name })}
      body={question.failure === null ? undefined : <span role="alert">{t('presetEditor.saveFailed', { why: question.failure })}</span>}
      confirmLabel={t('presetDrafts.closeSave')}
      alternativeLabel={t('presetDrafts.closeDontSave')}
      defaultAnswer="confirm"
      onAnswer={answer => question.answer(answer === 'confirm' ? 'save' : answer === 'alternative' ? 'discard' : 'cancel')}
    />
  )
}
