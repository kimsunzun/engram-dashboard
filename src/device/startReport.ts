// What main shows after a start, reported to a phone's shell: it counts the starts that never came to show their tabs, and after three in a row it asks before it
//   restores the saved screen. A new way to fail at start has to report here as well.
// ADR-0557
import { invoke } from '@tauri-apps/api/core'

import { isPhone } from './phone'

/** The words of `PageShows` (`src-tauri/src/mobile/starts.rs`). */
export type StartShows = 'tabs' | 'tabs_not_loaded' | 'error_page'

// One at a time: an error page right after the tabs must not arrive before them.
let sent: Promise<void> = Promise.resolve()

export function reportStart(shows: StartShows): void {
  if (!isPhone()) return
  sent = sent
    .then(() => invoke<void>('report_start', { shows }))
    .catch(e => console.warn(`[startReport] report_start(${shows}) failed:`, e))
}
