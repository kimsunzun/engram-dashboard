// The library slot's centre pane — the folder's items, filter and search (P2 builds it on `LibraryPaneProps`).

import { t } from '../../../i18n'
import type { LibraryPaneProps } from '../paneProps'

export default function LibraryListPane(_props: LibraryPaneProps) {
  return <p className="text-muted">{t('library.panePending')}</p>
}
