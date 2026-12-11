// Where a preset's problem rows land in the editor: the row each one marks, how bad it is, and the worst mark a collapsed preset
//   row carries for what it contains. The rows come from the daemon (`preset.get` for the file, `preset.check` for a draft);
//   nothing here judges an entry itself.
// A row is named by its key: the preset rows it sits under (from the editor's top level down) and its own path — a folder entry's
//   path carries the daemon's `folder:` tag, as the problem rows name it (agent `launch.rs`).

import type { ProblemRow } from '../../api/busTypes'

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
 * ⚠ for what a launch skips — a missing item, and a mount that is not registered or not there; ⛔ for what blocks it (a broken
 * or unreadable item, a conflict, a mount that cannot be used). Same split as `ProblemRow`'s own doc.
 */
export function severityOf(row: ProblemRow): Severity {
  if (row.kind === 'missing') return 'warning'
  if (row.kind === 'library_unavailable') {
    const message = (row.args as { message?: unknown } | null)?.message
    return message === 'not registered' || message === 'missing' ? 'warning' : 'blocking'
  }
  return 'blocking'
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

/** The problem rows by the key of each row they mark. */
export function marksByRow(rows: readonly ProblemRow[], root: string): Map<string, ProblemRow[]> {
  const marks = new Map<string, ProblemRow[]>()
  for (const row of rows) {
    for (const key of targetsOf(row, root)) marks.set(key, [...(marks.get(key) ?? []), row])
  }
  return marks
}

/** The worst mark of the rows under the preset row `key`, at any depth — its own mark not included. */
export function worstInside(marks: ReadonlyMap<string, ProblemRow[]>, key: string): Severity | null {
  const prefix = key + KEY_SEPARATOR
  const inside: ProblemRow[] = []
  for (const [k, rows] of marks) if (k.startsWith(prefix)) inside.push(...rows)
  return worst(inside)
}
