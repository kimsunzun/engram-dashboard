// The contract between `LibrarySlot` and its three panes — the tree (`tree/`), the list (`list/`) and the detail (`detail/`). Each
//   pane owns its folder and reads or writes the rest only through these props, the query hooks (`libraryQueries`), the shared
//   helpers (`kindIcon`, `mountState`) and `ContextMenu` (`src/components/ui`).

import type { LibraryStatusOk } from '../../api/busTypes'
import type { LibraryActions } from './libraryActions'
import type { LibraryQuery } from './libraryQueries'
import type { LibraryViewState } from './libraryViewStore'

export interface LibraryPaneProps {
  /** The library number (1–4) this slot shows. */
  number: number
  /** That number's view state as the shell last sent it — folder, selection, expanded, sort, filter, built-in shown. */
  view: LibraryViewState
  /** `library.status` — the mounts and their state, read once for the slot. */
  status: LibraryQuery<LibraryStatusOk>
  /** That number's view-state writes (the shell's notice then updates `view`). */
  actions: LibraryActions
}
