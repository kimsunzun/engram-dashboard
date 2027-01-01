// This window's close questions (`draftClose.ts`) on the shared confirmation dialog — "Save changes to <name>?" [Save] [Don't save] [Cancel], with [Save] the default
//   (Enter), and "Close the terminal?" [Close] [Cancel], with [Cancel] the default as for the stop of an agent that works. A question stays up until the close has settled,
//   with the dialog's waiting look. Mounted once per tab window.
// ADR-0338 decision 10 · ADR-0603 decision 3

import { useEffect } from 'react'

import { t } from '../../i18n'
import { ConfirmDialog } from '../ui/ConfirmDialog'
import { useDaemonWait } from '../ui/daemonWait'
import { useDialogReturn } from '../ui/useDialogReturn'
import { giveUpClose, useCloseQuestion, type DraftQuestion, type TerminalQuestion } from './draftClose'

export default function DraftQuestionHost() {
  const question = useCloseQuestion()
  useEffect(() => giveUpClose, [])
  useDialogReturn(question !== null)
  // Keyed by question: a save still out when its close was given up holds nothing of the next question, and the next draft is a new question
  //   (ADR-0547) — the line why an answer did not go through is not one.
  if (question === null) return null
  return question.about === 'draft' ? <AboutDraft key={question.key} question={question} /> : <AboutTerminals key={question.key} question={question} />
}

function AboutDraft({ question }: { question: DraftQuestion }) {
  const wait = useDaemonWait()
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

function AboutTerminals({ question }: { question: TerminalQuestion }) {
  const wait = useDaemonWait()
  const one = question.count === 1
  return (
    <ConfirmDialog
      testId="terminal-close"
      title={one ? t('terminal.closeTitle') : t('terminal.closeManyTitle', { count: String(question.count) })}
      body={one ? t('terminal.closeBody') : t('terminal.closeManyBody')}
      confirmLabel={t('terminal.close')}
      danger
      waiting={{ wait, busyLabel: t('terminal.close') }}
      onAnswer={answer => {
        if (answer === 'cancel') question.cancel()
        else void wait.run(question.carryOut, answer)
      }}
    />
  )
}
