// One band per failed "Create agent" that no agent row carries (`lib/createFailures.ts`) — drawn on the notice layer (`NoticeOverlay`) of
//   every window. A launch block is written from its reasons, in the block window's words, as at a row; any other refusal in its own text. A
//   lost answer is no failure yet, so it is a warning.

import { useSyncExternalStore } from 'react'

import { LaunchRefusedError } from '../../api/agentClient'
import { t } from '../../i18n'
import { useLanguage } from '../../i18n/react'
import { createFailures, dismissCreateFailure, subscribeCreateFailures } from '../../lib/createFailures'
import { blockReasonText } from '../../lib/launchText'
import { isNoAnswer } from '../../lib/refusalCode'
import NoticeBand from './NoticeBand'

function failureText(error: unknown): string {
  if (isNoAnswer(error)) return t('agentTree.createMayFinish')
  const refused = error instanceof LaunchRefusedError ? error : null
  const reasons = refused?.blocked?.reasons ?? []
  const err =
    reasons.length > 0
      ? reasons.map(blockReasonText).join(t('agentTree.blockReasonSeparator'))
      : error instanceof Error
        ? error.message
        : String(error)
  return refused?.createdAgentId != null ? t('agentTree.createdNotStarted', { err }) : t('agentTree.createFailed', { err })
}

export function CreateFailureNotices() {
  useLanguage()
  const failures = useSyncExternalStore(subscribeCreateFailures, createFailures)
  return (
    <>
      {failures.map(({ id, error }) => (
        <NoticeBand
          key={id}
          {...(isNoAnswer(error) ? ({ severity: 'warning', role: 'status' } as const) : ({ severity: 'danger', role: 'alert' } as const))}
          data-create-failure=""
          dismissLabel={t('agentTree.dismissCreateFailed')}
          onDismiss={() => dismissCreateFailure(id)}
        >
          {failureText(error)}
        </NoticeBand>
      ))}
    </>
  )
}
