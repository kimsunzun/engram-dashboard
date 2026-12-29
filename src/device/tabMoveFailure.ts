// The band of the last move of a tab's menu that was refused (failure-reporting rule a: the menu is gone by then); the next move takes it away.

import { t } from '../i18n'
import { showFailures } from '../store/failureBandStore'

/** `why` = the shell's own sentence. */
export function reportTabMoveFailure(why: string): void {
  showFailures('tabMove', [
    {
      id: 'last',
      severity: 'danger',
      role: 'alert',
      words: () => t('touch.tabMoveFailed', { err: why }),
      dismissLabel: () => t('touch.dismissTabMoveFailed'),
      dismiss: clearTabMoveFailure,
      mark: { 'data-tab-move-failure': '' },
    },
  ])
}

export function clearTabMoveFailure(): void {
  showFailures('tabMove', [])
}
