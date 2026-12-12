// Where a preset's problem rows land in the editor: the row each one marks, how bad it is, and the worst mark a collapsed preset
//   row carries for what it contains. The rows come from the daemon (`preset.get` for the file, `preset.check` for a draft);
//   nothing here judges an entry itself.
// A row is named by its key: the preset rows it sits under (from the editor's top level down) and its own path — a folder entry's
//   path carries the daemon's `folder:` tag, as the problem rows name it (agent `launch.rs`).

import type { ProblemRow, ReasonRow } from '../../api/busTypes'

export type Severity = 'warning' | 'blocking'

const KEY_SEPARATOR = '\x1f'
const FOLDER_ITEM_PREFIX = 'folder:'

/** The key of the row for `path` under the preset rows `chain` (outermost first; empty = the editor's top level). */
export function rowKey(chain: readonly string[], path: string): string {
  return [...chain, path].join(KEY_SEPARATOR)
}

/** How a folder entry is named in a problem row and in a row key. */
export function folderItem(path: string): string {
  return FOLDER_ITEM_PREFIX + path
}

/** The preset rows and the item a key names — the inverse of [`rowKey`]. */
export function splitKey(key: string): { chain: string[]; item: string } {
  const parts = key.split(KEY_SEPARATOR)
  return { chain: parts.slice(0, -1), item: parts[parts.length - 1] }
}

/**
 * The `message` words of an absent mount (asset-library `resolve.rs` `RootState::Absent`: `NOT_REGISTERED`, and
 * `FolderStatus::why`) — a launch skips its items. The row carries no other field that tells absent from unusable; an unusable
 * mount's message is the OS's own diagnostic.
 */
const ABSENT_MOUNT_WORDS: ReadonlySet<unknown> = new Set(['not registered', 'missing', 'not a folder'])

/**
 * ⚠ for what a launch skips — a missing item, and an absent mount; ⛔ for what blocks it (a broken or unreadable item, a conflict,
 * a mount that is there but cannot be used). The split of `resolve.rs` `skips`.
 */
export function severityOf(row: ProblemRow): Severity {
  if (row.kind === 'missing') return 'warning'
  if (row.kind === 'library_unavailable') {
    return ABSENT_MOUNT_WORDS.has((row.args as { message?: unknown } | null)?.message) ? 'warning' : 'blocking'
  }
  return 'blocking'
}

/**
 * A row's own `PresetEntryRow.state` (from `preset.get`) as a problem row about it — for a row no problem row names, as the items
 * of a mount that cannot be read (one `library_unavailable` row stands for them, naming no item).
 */
export function stateProblem(state: ReasonRow, item: string, via: readonly string[]): ProblemRow {
  const kind = state.code === 'not-found' ? 'missing' : state.code === 'library-unavailable' ? 'library_unavailable' : 'broken'
  return { kind, item, via: [...via], code: state.code, args: state.args, line: state.line ?? null }
}

export function worst(rows: readonly ProblemRow[]): Severity | null {
  if (rows.length === 0) return null
  return rows.some(r => severityOf(r) === 'blocking') ? 'blocking' : 'warning'
}

/** `via` starts at the preset the expansion started from — the editor's own preset, which is no row of its own. */
function chainOf(via: readonly string[], root: string): string[] {
  return via[0] === root ? via.slice(1) : [...via]
}

/** The keys of the rows a problem row is about: its item, or every item of a conflict; none for a mount's row. */
export function targetsOf(row: ProblemRow, root: string): string[] {
  if (row.kind === 'conflict') return (row.items ?? []).map(entry => rowKey(chainOf(entry.via, root), entry.item))
  if (row.item == null) return []
  return [rowKey(chainOf(row.via ?? [], root), row.item)]
}

/** The codes of a list entry the daemon's reader cannot model (asset-library `format/read.rs` `read_item` · `read_folder`). */
const UNMODELED_CODES: ReadonlySet<string> = new Set(['item-shape-invalid', 'item-path-invalid', 'backend-tag-unknown'])

/**
 * The open preset's own line problems about entries the daemon cannot model in one of `lists` — a save that sends such a list
 * replaces it whole and drops them (ADR-0338). They are the `broken` rows naming the preset itself with no chain, `args` =
 * `{list, index, …}`. Read them from `preset.get`: a `preset.check` leaves out the line problems of the entries a save drops.
 */
export function unmodeledRows(rows: readonly ProblemRow[], root: string, lists: ReadonlySet<string>): ProblemRow[] {
  return rows.filter(row => {
    const list = (row.args as { list?: unknown } | null)?.list
    return (
      row.kind === 'broken' &&
      row.item === root &&
      (row.via ?? []).length === 0 &&
      UNMODELED_CODES.has(row.code) &&
      typeof list === 'string' &&
      lists.has(list)
    )
  })
}

/** The problem rows by the key of each row they mark. */
export function marksByRow(rows: readonly ProblemRow[], root: string): Map<string, ProblemRow[]> {
  const marks = new Map<string, ProblemRow[]>()
  for (const row of rows) {
    for (const key of targetsOf(row, root)) marks.set(key, [...(marks.get(key) ?? []), row])
  }
  return marks
}

/** Whether the row `key` sits under the preset row `preset`, at any depth. */
export function isInside(key: string, preset: string): boolean {
  return key.startsWith(preset + KEY_SEPARATOR)
}

/** The worst mark of the rows under the preset row `key`, at any depth — its own mark not included. */
export function worstInside(marks: ReadonlyMap<string, ProblemRow[]>, key: string): Severity | null {
  const inside: ProblemRow[] = []
  for (const [k, rows] of marks) if (isInside(k, key)) inside.push(...rows)
  return worst(inside)
}
