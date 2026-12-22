// One library number's view-state writes — each is the shell command the LLM sends over the bus (`libraryView.*`), run through the
//   library screen's invoke (`runLibraryScreenCommand`). Nothing is written here: the shell's notice brings the new state to
//   `libraryViewStore`.
// ADR-0428

import { runLibraryScreenCommand, type LibrarySortColumn } from '../../api/libraryScreenCommand'

export type { LibrarySortColumn }

/** A layout write — each field omitted keeps its value. `sort_column: null` = the default order (folders first, then name). */
export interface LibraryLayoutChange {
  /** The screen's pane sizes — what each entry means is `LibrarySlot`'s (`DEFAULT_PANE_WIDTHS` there). */
  widths?: number[]
  sort_column?: LibrarySortColumn | null
  sort_descending?: boolean
  /** Kinds checked in "Filter": instruction · skill · hook · settings · preset; `[]` = all show. */
  filter?: string[]
  /** The folders open in the tree — the whole list. */
  expanded?: string[]
  show_builtin?: boolean
}

/**
 * The writes of one library number. Each resolves when the shell applied it and rejects with the shell's refusal
 * (`BusCommandError` — e.g. `CONFLICT` with `bytes` · `limit_bytes` past the saved size cap); the caller shows or logs it.
 */
export interface LibraryActions {
  /** Shows `folder` (a library path, `<mount>/…`) in the list; `null` = the top (the mounts). Back records it. */
  navigate(folder: string | null): Promise<void>
  /** Resolves whether it moved (`false` = nothing to go back to). */
  back(): Promise<boolean>
  forward(): Promise<boolean>
  /** `kinds` = the kinds present in the selection: folder · instruction · skill · hook · settings · preset · file. */
  select(paths: string[], kinds: string[]): Promise<void>
  setLayout(change: LibraryLayoutChange): Promise<void>
  /**
   * Goes to an item's place in this number: opens the folders above `path` in the tree, shows its folder (back records it), selects
   * it and shows this number's slot.
   */
  reveal(path: string): Promise<void>
  /** Opens or collapses one header the four numbers share (`library` · `detail.presets` · `detail.agents` · `detail.files` …). */
  setCollapse(id: string, open: boolean): Promise<void>
}

export function libraryActions(number: number): LibraryActions {
  return {
    async navigate(folder) {
      await runLibraryScreenCommand('libraryView.navigate', { number, folder })
    },
    async back() {
      return (await runLibraryScreenCommand('libraryView.back', { number })).moved
    },
    async forward() {
      return (await runLibraryScreenCommand('libraryView.forward', { number })).moved
    },
    async select(paths, kinds) {
      await runLibraryScreenCommand('libraryView.select', { number, paths, kinds })
    },
    async setLayout({ sort_column, ...rest }) {
      await runLibraryScreenCommand('libraryView.setLayout', {
        number,
        ...rest,
        ...(sort_column === undefined ? {} : { sort_column: sort_column ?? 'none' }),
      })
    },
    async reveal(path) {
      await runLibraryScreenCommand('libraryView.reveal', { number, path })
    },
    async setCollapse(id, open) {
      await runLibraryScreenCommand('libraryView.setCollapse', { id, open })
    },
  }
}
