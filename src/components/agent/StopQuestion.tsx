// The question of a person's stop (`stopAgent.ts`) — "Stop “builder”?" with "Do not ask me again", on the shared confirmation dialog. One per window.
// ★It waits while another dialog is open★, the question of another agent included: one dialog at a time (settings-ui rule 11). Once shown it stays
//   until it is answered, also when the agent's turn ends meanwhile.
// ADR-0576

import { useState, useSyncExternalStore } from 'react'

import { t } from '../../i18n'
import { useLanguage } from '../../i18n/react'
import { ConfirmDialog } from '../ui/ConfirmDialog'
import { useModalOpen } from '../ui/modalStack'
import { useDialogReturn } from '../ui/useDialogReturn'
import { STOP_CONFIRM_ID, stopQuestion, subscribeStopQuestion } from './stopAgent'

export default function StopQuestion() {
  useLanguage()
  const question = useSyncExternalStore(subscribeStopQuestion, stopQuestion)
  const anyDialog = useModalOpen()
  const [shownId, setShownId] = useState<number | null>(null)
  // During render: the question's own dialog counts as an open one from its first commit on.
  if (question !== null && shownId !== question.id && !anyDialog) setShownId(question.id)
  const shown = question !== null && shownId === question.id
  useDialogReturn(shown)
  if (!shown) return null
  return (
    <ConfirmDialog
      key={question.id}
      testId="agent-stop"
      title={t('agent.stopTitle', { name: question.name })}
      body={t('agent.stopBody')}
      confirmLabel={t('agent.rowKill')}
      hideId={STOP_CONFIRM_ID}
      appearedByItself={question.late}
      onAnswer={answer => question.answer(answer === 'confirm')}
    />
  )
}
