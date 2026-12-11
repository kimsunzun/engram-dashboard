// The library slot's left pane — the mounts and the folder tree (P1 builds it on `LibraryPaneProps`).

import { t } from '../../../i18n'
import type { LibraryPaneProps } from '../paneProps'

export default function LibraryTreePane(_props: LibraryPaneProps) {
  return <p className="text-muted">{t('library.panePending')}</p>
}
