// The failure bands of this window (`store/failureBandStore.ts`) — drawn on the notice layer (`NoticeOverlay`) of every window.

import { useLanguage } from '../../i18n/react'
import { useFailureBands } from '../../store/failureBandStore'
import NoticeBand from './NoticeBand'

export function FailureNotices() {
  useLanguage()
  return useFailureBands().map(({ id, severity, role, words, dismissLabel, lines, hideAfter, dismiss, mark }) => (
    <NoticeBand key={id} severity={severity} role={role} {...mark} dismissLabel={dismissLabel()} hideAfter={hideAfter} onDismiss={dismiss}>
      {lines ? <span className="whitespace-pre-line">{words()}</span> : words()}
    </NoticeBand>
  ))
}
