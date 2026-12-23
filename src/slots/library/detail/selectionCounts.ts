// "N items selected" with a count per kind (PRD R15): the client counts, from the selection the shell holds. The shell keeps one
//   kind word per kind present (`selection_kinds`), not one per path, so a selection of one kind is counted from that word alone
//   and a mixed one from the folder listing's rows. When a selected path is not in that listing (a search hit from a subfolder),
//   no per-kind counts are given at all — only the total — rather than a misleading bucket.

import type { LibraryKind, LibraryListOk } from '../../../api/busTypes'

/** The selection's kind words (the shell's `ITEM_KINDS`). */
export type SelectionKind = 'folder' | 'instruction' | 'skill' | 'hook' | 'settings' | 'preset' | 'file'

/** The order the counts are listed in — the filter's kind order, folders first. */
export const SELECTION_KIND_ORDER: readonly SelectionKind[] = ['folder', 'instruction', 'skill', 'hook', 'settings', 'preset', 'file']

const KNOWN = new Set<string>(SELECTION_KIND_ORDER)

/** The selection word of a list row's kind — a skill's or a hook's file stands for its skill or hook; `null` = a broken row. */
export function selectionKindOf(kind: LibraryKind | null | undefined): SelectionKind {
  switch (kind) {
    case 'Instruction':
      return 'instruction'
    case 'Skill':
    case 'SkillFile':
      return 'skill'
    case 'Hook':
    case 'HookFile':
      return 'hook'
    case 'Settings':
      return 'settings'
    case 'Preset':
      return 'preset'
    default:
      return 'file'
  }
}

/** Whether the selection's kinds can be counted without the listing (one kind word for every path). */
export function countsNeedListing(kinds: readonly string[]): boolean {
  return !(kinds.length === 1 && KNOWN.has(kinds[0]))
}

/**
 * The non-zero counts per kind, in `SELECTION_KIND_ORDER`; `null` = some path's kind is not known here (no listing yet, or a
 * path the listing does not hold) — show the total only.
 */
export function selectionCounts(
  paths: readonly string[],
  kinds: readonly string[],
  listing: LibraryListOk | undefined,
): { kind: SelectionKind; count: number }[] | null {
  if (!countsNeedListing(kinds)) return [{ kind: kinds[0] as SelectionKind, count: paths.length }]
  if (listing === undefined) return null
  const byPath = new Map<string, SelectionKind>()
  for (const folder of listing.folders) byPath.set(folder.path, 'folder')
  for (const row of listing.rows) byPath.set(row.path, selectionKindOf(row.kind))
  const tally = new Map<SelectionKind, number>()
  for (const path of paths) {
    const kind = byPath.get(path)
    if (kind === undefined) return null
    tally.set(kind, (tally.get(kind) ?? 0) + 1)
  }
  return SELECTION_KIND_ORDER.filter(kind => tally.has(kind)).map(kind => ({ kind, count: tally.get(kind) ?? 0 }))
}
