// The band of a refused move from a tab's menu (`tabMoveFailure.ts`), on the notice layer of every window.

import { useSyncExternalStore } from 'react'

import NoticeBand from '../components/layout/NoticeBand'
import { t } from '../i18n'
import { useLanguage } from '../i18n/react'
import { clearTabMoveFailure, subscribeTabMoveFailure, tabMoveFailure } from './tabMoveFailure'

export function TabMoveNotice() {
  // ADR-0373: the sentence follows a language change while the band is open.
  useLanguage()
  const why = useSyncExternalStore(subscribeTabMoveFailure, tabMoveFailure)
  if (why === null) return null
  return (
    <NoticeBand severity="danger" role="alert" data-tab-move-failure="" dismissLabel={t('touch.dismissTabMoveFailed')} onDismiss={clearTabMoveFailure}>
      {t('touch.tabMoveFailed', { err: why })}
    </NoticeBand>
  )
}
