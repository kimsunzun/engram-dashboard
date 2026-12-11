// The library slot's right pane — the selected item's detail (P3 builds it on `LibraryPaneProps`). With nothing selected it shows
//   the dimmed "Select an item to see details." (PRD R15).

import { t } from '../../../i18n'
import type { LibraryPaneProps } from '../paneProps'

export default function LibraryDetailPane(_props: LibraryPaneProps) {
  return <p className="text-muted">{t('library.noSelection')}</p>
}
