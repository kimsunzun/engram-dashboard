// Where the notice layer of this window is (`NoticeOverlay.tsx`, over the top of the canvas), for who has to stay clear of it or of its focus.

import { belowTitleRow } from '../ui/modalStack'

export const NOTICE_LAYER = '[data-testid="notice-overlay"]'

/** The first line, in page px, that neither the title row nor a notice now covers. */
export function belowNotices(): number {
  // As high as the bands it draws: without one it ends where the title row does.
  const bands = document.querySelector(NOTICE_LAYER)?.getBoundingClientRect().bottom ?? 0
  return Math.max(belowTitleRow().top, bands)
}
