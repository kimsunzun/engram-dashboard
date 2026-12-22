// The tree pane's rows, built from two daemon reads: the mounts from `library.status` (with their state, checked now) and the folders
//   inside them from `library.folders` (flat, by library path). The screen places the built-in mount itself — last, after the user
//   mounts in the daemon's order — whatever order the daemon answers in (PRD R43).

import type { LibraryFoldersOk, LibraryStatusOk } from '../../../api/busTypes'

export type MountStatusRow = LibraryStatusOk['mounts'][number]
export type LibraryFolderRow = LibraryFoldersOk['folders'][number]

/** One tree row. `id` is its library path — a mount's is its name — so it is what `libraryView.navigate` and `expanded` take. */
export interface TreeRow {
  id: string
  /** The shown name; react-arborist's type-ahead reads it too. */
  name: string
  /** A mount row carries its status row; `null` = a folder inside a mount. */
  mount: MountStatusRow | null
  /** A folder holding a `SKILL.md` or a `hooks.json` (`library.folders` flags); `false` for a mount row. */
  skill: boolean
  hook: boolean
  /** `null` = no subfolders (react-arborist draws a leaf). */
  children: TreeRow[] | null
}

function parentOf(path: string): string | null {
  const cut = path.lastIndexOf('/')
  return cut < 0 ? null : path.slice(0, cut)
}

const byName = (a: TreeRow, b: TreeRow) => a.name.localeCompare(b.name, undefined, { sensitivity: 'base' }) || a.name.localeCompare(b.name)

/**
 * The tree's top rows: the user mounts in status order, then the built-in mount when `showBuiltin`, each with its folders nested
 * by path and sorted by name. A folder whose parent is not among the rows — its mount answered by one read and not yet by the
 * other — waits for the next read.
 */
export function buildTree(mounts: readonly MountStatusRow[], folders: readonly LibraryFolderRow[], showBuiltin: boolean): TreeRow[] {
  const ordered = [...mounts.filter(m => !m.builtin), ...(showBuiltin ? mounts.filter(m => m.builtin) : [])]
  const rows = new Map<string, TreeRow>()
  const tops = ordered.map(mount => {
    const row: TreeRow = { id: mount.name, name: mount.name, mount, skill: false, hook: false, children: null }
    rows.set(row.id, row)
    return row
  })
  // A mount's own row in `library.folders` (it carries a state) is the status row's.
  const inner = folders.filter(f => f.state == null).sort((a, b) => a.path.length - b.path.length)
  for (const folder of inner) {
    const parent = rows.get(parentOf(folder.path) ?? '')
    if (!parent) continue
    const row: TreeRow = { id: folder.path, name: folder.name, mount: null, skill: folder.skill, hook: folder.hook, children: null }
    rows.set(row.id, row)
    ;(parent.children ??= []).push(row)
  }
  for (const row of rows.values()) row.children?.sort(byName)
  return tops
}

/** Whether `path` is the mount `mount` or inside it — mount names compare without case, as the daemon's do. */
export function inMount(path: string, mount: string): boolean {
  const p = path.toLowerCase()
  const m = mount.toLowerCase()
  return p === m || p.startsWith(`${m}/`)
}

/** `path` under the mount's new name after a rename of `from` to `to`; `null` when it is not in `from`. */
export function renamedPath(path: string, from: string, to: string): string | null {
  return inMount(path, from) ? to + path.slice(from.length) : null
}

/** Whether two id lists hold the same ids. */
export function sameIds(a: readonly string[], b: readonly string[]): boolean {
  if (a.length !== b.length) return false
  const set = new Set(a)
  return b.every(id => set.has(id))
}

/** `expanded` with `id` opened or closed, the others in their order; the same array when nothing changes. */
export function withExpanded(expanded: readonly string[], id: string, open: boolean): readonly string[] {
  const has = expanded.includes(id)
  if (has === open) return expanded
  return open ? [...expanded, id] : expanded.filter(e => e !== id)
}
