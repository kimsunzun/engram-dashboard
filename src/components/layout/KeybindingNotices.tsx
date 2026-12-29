// The keymap's file band (failure-reporting rule c) — drawn on the notice layer (`NoticeOverlay`) of every window while the loaded keybindings file is not
//   applied (`newer` · `unusable` · `oversized` · `unreadable`) or rows of it were skipped. Closing it hides it until the shell publishes another
//   snapshot (`rev`).

import { useCallback, useState, useSyncExternalStore } from 'react'

import { keybindingsClient, type KeybindingsClient, type KeybindingsSnapshot } from '../../api/keybindingsClient'
import { t } from '../../i18n'
import { useLanguage } from '../../i18n/react'
import { userRowsOf } from '../../keymap/rows'
import NoticeBand from './NoticeBand'

function fileSentence(snap: KeybindingsSnapshot): string | null {
  switch (snap.file) {
    case 'newer':
      return t('keybindings.fileNewer')
    case 'unusable':
      return t('keybindings.fileUnusable')
    case 'oversized':
      return t('keybindings.fileOversized')
    case 'unreadable':
      return t('keybindings.fileUnreadable')
    case 'ok':
    case 'missing':
      return null
  }
}

/** `client` = the place a test plugs in a fake (ADR-0012) — production uses the window's client. */
export function KeybindingsFileNotice({ client = keybindingsClient }: { client?: KeybindingsClient }) {
  // ADR-0373: follows a language change while the band is open.
  useLanguage()
  const subscribe = useCallback((listener: () => void) => client.subscribe(() => listener()), [client])
  const snap = useSyncExternalStore(subscribe, () => client.snapshot())
  const [dismissedRev, setDismissedRev] = useState<number | null>(null)
  if (snap === null || snap.rev === dismissedRev) return null
  const sentence = fileSentence(snap)
  const skipped = userRowsOf(snap).problems.length
  if (sentence === null && skipped === 0) return null
  return (
    <NoticeBand
      severity="warning"
      role="status"
      data-keybindings-file={snap.file}
      dismissLabel={t('keybindings.dismissFileNotice')}
      onDismiss={() => setDismissedRev(snap.rev)}
    >
      {[sentence, skipped > 0 ? t('keybindings.rowsSkipped', { count: String(skipped) }) : null]
        .filter(Boolean)
        .join(' ')}
    </NoticeBand>
  )
}
