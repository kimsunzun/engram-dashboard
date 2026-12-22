// The short label and tooltip of a mount that cannot be used — shared by the tree's mount rows, the list's top rows and the detail
//   location. The wire has `ok` | `missing` | `unreadable`, and `unreadable` also covers "did not answer" and "overlaps an earlier
//   mount" with the reason only in free text, so every non-`missing` problem shows "(unreadable)" with that reason as the tooltip
//   (PRD R8 — no grey; the warning colour is the caller's `--cue-warning`).
// ADR-0428

import { t } from '../../i18n'

export interface MountStateCue {
  label: string
  /** The daemon's reason (path · OS error), `null` when it gave none. */
  tooltip: string | null
}

/** `null` = nothing to show: a usable mount (`ok`) or a folder inside a mount (no state). */
export function mountStateCue(state: string | null | undefined, why: string | null | undefined): MountStateCue | null {
  if (state == null || state === 'ok') return null
  return {
    label: state === 'missing' ? t('library.mountMissing') : t('library.mountUnreadable'),
    tooltip: why ? why : null,
  }
}
