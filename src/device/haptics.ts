// The tick a finger feels when a menu opens (Android's long press gives one; a page's own menu gets none from the system).

import { coarsePointer } from './pointer'

const TICK_MS = 10

export function tick(): void {
  // Absent in WebKit; Chromium refuses it, without an error, until the page was touched once.
  if (coarsePointer()) navigator.vibrate?.(TICK_MS)
}
