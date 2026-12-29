// The library list's rows as the screen draws them, built from one `library.list` answer: folders first in any column and direction,
//   the built-in mount last at the top (the daemon's order is not relied on — PRD R43), kinds in the filter's fixed order (R12 · R13),
//   and equal values by name ascending. Pure — the pane and its tests share it.
// ADR-0420

import type { LibraryKind, LibraryListOk, LibraryNewFileArgs, ReasonRow } from '../../../api/busTypes'
import { isPhone } from '../../../device/phone'
import { lastPart } from '../../../lib/libraryPath'
import type { LibraryItemKind } from '../kindIcon'
import type { LibrarySortColumn } from '../libraryActions'

type ListRow = LibraryListOk['rows'][number]
type ListFolderRow = LibraryListOk['folders'][number]

/** The reserved name of the built-in mount (`BUILTIN_MOUNT` in the asset-library crate). */
export const BUILTIN_MOUNT = 'built-in'

/** One drawn row — a plain folder (`ListFolderRow`, a mount at the top) or an item (`ListRow`). */
export interface ListItem {
  path: string
  /** As the row shows it: a skill's is the one its SKILL.md gives, not its folder's (`nameOnDisk`). */
  name: string
  /** `'Folder'` for a plain folder or a mount; `null` for a broken file or the row of a folder behind a link. */
  kind: LibraryItemKind
  /** Sorted with the folders and entered by a double-click: plain folders, skill folders, hook folders. */
  folderish: boolean
  /** `null` for a folder — it has no reference count. */
  references: number | null
  description: string
  /** Why an item does not read (`ListRow.state`). */
  problem: ReasonRow | null
  /** A mount's state at the top (`ok` | `missing` | `unreadable`) and its reason. */
  mountState: string | null
  mountWhy: string | null
  /** A built-in item beside the file Engram ships (`ListRow.default_state`): `edited` | `same`; `null` = none shipped. */
  defaultState: 'edited' | 'same' | null
}

/** The kinds "Filter" checks, in their fixed order — the shell's `FILTER_KINDS`. */
export const FILTER_KINDS = ['instruction', 'skill', 'hook', 'settings', 'preset'] as const
export type FilterKind = (typeof FILTER_KINDS)[number]

// `library.list {kinds}` matches `SkillFile` / `HookFile` only by themselves, so a checked skill or hook sends both.
const FILTER_WIRE: Record<FilterKind, LibraryKind[]> = {
  instruction: ['Instruction'],
  skill: ['Skill', 'SkillFile'],
  hook: ['Hook', 'HookFile'],
  settings: ['Settings'],
  preset: ['Preset'],
}

/** The `kinds` argument of `library.list` for the checked filter words; `null` = nothing checked = every kind. */
export function filterWireKinds(filter: readonly string[]): LibraryKind[] | null {
  const kinds = FILTER_KINDS.filter(k => filter.includes(k)).flatMap(k => FILTER_WIRE[k])
  return kinds.length > 0 ? kinds : null
}

/** The filter with `kind` switched, kept in the fixed order. */
export function toggledFilter(filter: readonly string[], kind: FilterKind): string[] {
  const on = new Set(filter)
  if (on.has(kind)) on.delete(kind)
  else on.add(kind)
  return FILTER_KINDS.filter(k => on.has(k))
}

const KIND_RANK: Record<LibraryKind, number> = {
  Instruction: 0,
  Skill: 1,
  SkillFile: 1,
  Hook: 2,
  HookFile: 2,
  Settings: 3,
  Preset: 4,
}

/** The selection kind word the shell keeps for an item (`ITEM_KINDS` in `src-tauri/src/layout/library_view.rs`). */
export function selectionKind(item: ListItem): string {
  switch (item.kind) {
    case 'Folder':
      return 'folder'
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
    case null:
      return 'file'
  }
}

/** The folder holding `path`; `null` for a mount (its parent is the library's top). */
export function parentFolder(path: string): string | null {
  const cut = path.lastIndexOf('/')
  return cut > 0 ? path.slice(0, cut) : null
}

function mountOf(path: string): string {
  const cut = path.indexOf('/')
  return cut < 0 ? path : path.slice(0, cut)
}

function folderItem(f: ListFolderRow): ListItem {
  return {
    path: f.path,
    name: f.name,
    kind: 'Folder',
    folderish: true,
    references: null,
    description: '',
    problem: null,
    mountState: f.state ?? null,
    mountWhy: f.state_why ?? null,
    defaultState: null,
  }
}

function rowItem(r: ListRow): ListItem {
  const kind = r.kind ?? null
  return {
    path: r.path,
    name: r.name,
    kind,
    folderish: kind === 'Skill' || kind === 'Hook',
    references: r.references,
    description: r.description,
    problem: r.state ?? null,
    mountState: null,
    mountWhy: null,
    defaultState: r.default_state === 'edited' || r.default_state === 'same' ? r.default_state : null,
  }
}

/** The answer's rows as items — the built-in mount's own rows and items left out when `showBuiltin` is off. */
export function listItems(answer: LibraryListOk, showBuiltin: boolean): ListItem[] {
  const items = [...answer.folders.map(folderItem), ...answer.rows.map(rowItem)]
  return showBuiltin ? items : items.filter(item => mountOf(item.path) !== BUILTIN_MOUNT)
}

const collator = new Intl.Collator(undefined, { sensitivity: 'base', numeric: true })

function byName(a: ListItem, b: ListItem): number {
  return collator.compare(a.name, b.name)
}

function kindRank(item: ListItem): number {
  if (item.kind === 'Folder') return -1
  // A broken row claims no kind — after every kind.
  return item.kind === null ? Number.MAX_SAFE_INTEGER : KIND_RANK[item.kind]
}

function locationOf(item: ListItem): string {
  return parentFolder(item.path) ?? ''
}

/**
 * The drawing order: folders first (by name, reversed only when sorting by name descending), then the items by `column` —
 * `null` = by name ascending; equal values by name ascending. At the library's top the built-in mount goes last.
 */
export function sortItems(
  items: readonly ListItem[],
  column: LibrarySortColumn | null,
  descending: boolean,
  atTop: boolean,
): ListItem[] {
  const sign = column !== null && descending ? -1 : 1
  const compare = (a: ListItem, b: ListItem): number => {
    if (atTop) {
      const builtin = Number(a.path === BUILTIN_MOUNT) - Number(b.path === BUILTIN_MOUNT)
      if (builtin !== 0) return builtin
    }
    if (a.folderish !== b.folderish) return a.folderish ? -1 : 1
    if (a.folderish) return column === 'name' ? sign * byName(a, b) : byName(a, b)
    switch (column) {
      case 'kind':
        return sign * (kindRank(a) - kindRank(b)) || byName(a, b)
      case 'location':
        return sign * collator.compare(locationOf(a), locationOf(b)) || byName(a, b)
      default:
        return sign * byName(a, b)
    }
  }
  return [...items].sort(compare)
}

/**
 * What a double-click does: enter a folder, open a file in the OS default app (PRD R15), or nothing — a preset (its selection opens it
 * in the edit area, step 13 ③) and the row of a folder behind a link (it cannot be entered).
 */
export function doubleClickAction(item: ListItem): 'enter' | 'open' | null {
  if (item.folderish) return 'enter'
  if (item.kind === 'Preset' || item.problem?.code === 'path-through-link') return null
  // A phone has no local copy of a PC's file to open.
  return isPhone() ? null : 'open'
}

/**
 * Why an item can be neither renamed nor deleted in the list: a mount's top (the tree renames and removes it; the built-in never), or behind a
 * link. `null` = it can.
 */
export function changeBlock(item: ListItem): 'mount' | 'builtin' | 'link' | null {
  if (item.path === BUILTIN_MOUNT) return 'builtin'
  if (parentFolder(item.path) === null) return 'mount'
  return item.problem?.code === 'path-through-link' ? 'link' : null
}

/** The name a rename changes and a delete names, whatever name the row shows. */
export function nameOnDisk(item: ListItem): string {
  return lastPart(item.path)
}

function extensionOf(name: string): string {
  const dot = name.lastIndexOf('.')
  return dot > 0 ? name.slice(dot).toLowerCase() : ''
}

/** Whether the file `item` loses or changes its extension as `name`; a folder has none, whatever dots its name holds. */
export function changesExtension(item: ListItem, name: string): boolean {
  const extension = extensionOf(nameOnDisk(item))
  return !item.folderish && extension !== '' && extension !== extensionOf(name)
}

/**
 * The row that has the focus once the one at `gone` has left the list: the next of the rows `before` that is still `shown`, else the one
 * before it; `null` = none is left.
 */
export function rowAfter(before: readonly string[], gone: string, shown: readonly string[]): string | null {
  const at = before.indexOf(gone)
  const left = new Set(shown)
  left.delete(gone)
  return before.slice(at + 1).find(path => left.has(path)) ?? before.slice(0, Math.max(at, 0)).reverse().find(path => left.has(path)) ?? null
}

/** The parts of `text` matching `query` (case-insensitive, every occurrence), for highlighting a search hit. */
export function matchParts(text: string, query: string): { text: string; hit: boolean }[] {
  const needle = query.toLocaleLowerCase()
  if (needle.length === 0) return [{ text, hit: false }]
  const hay = text.toLocaleLowerCase()
  const parts: { text: string; hit: boolean }[] = []
  let from = 0
  for (let at = hay.indexOf(needle); at >= 0; at = hay.indexOf(needle, at + needle.length)) {
    if (at > from) parts.push({ text: text.slice(from, at), hit: false })
    parts.push({ text: text.slice(at, at + needle.length), hit: true })
    from = at + needle.length
  }
  if (from < text.length) parts.push({ text: text.slice(from), hit: false })
  return parts
}

/** One entry of "New ▸" — a folder or a file kind of `library.newFile`. */
export interface NewItemKind {
  id: 'folder' | 'markdown' | 'settings' | 'preset' | 'hooks'
  file: LibraryNewFileArgs['kind'] | null
  /** The kind its row shows, and the selection kind of what it makes (`selectionKind`). */
  kind: LibraryItemKind
  selectionKind: string
  /** Always English, whatever the UI language (PRD R17 · OD4 — a name lands in shared preset paths). */
  defaultName: string
}

/** "New ▸" in its order — "hooks.json" last (PRD R17). */
export const NEW_ITEM_KINDS: readonly NewItemKind[] = [
  { id: 'folder', file: null, kind: 'Folder', selectionKind: 'folder', defaultName: 'New folder' },
  { id: 'markdown', file: 'Markdown', kind: 'Instruction', selectionKind: 'instruction', defaultName: 'New markdown.md' },
  { id: 'settings', file: 'Settings', kind: 'Settings', selectionKind: 'settings', defaultName: 'New settings.yaml' },
  { id: 'preset', file: 'Preset', kind: 'Preset', selectionKind: 'preset', defaultName: 'New preset.yaml' },
  { id: 'hooks', file: 'Hook', kind: 'HookFile', selectionKind: 'hook', defaultName: 'hooks.json' },
]

/** `name` with the copy number `n` (≥ 2) before its extension: `New markdown.md` → `New markdown (2).md`. A folder has no extension. */
export function numberedName(name: string, n: number, isFolder: boolean): string {
  if (n < 2) return name
  const dot = isFolder ? -1 : name.lastIndexOf('.')
  return dot > 0 ? `${name.slice(0, dot)} (${n})${name.slice(dot)}` : `${name} (${n})`
}

/** The first of `name`, `name (2)`, `name (3)` … not in `taken` (compared case-insensitively, as Windows names are) — PRD R17. */
export function firstFreeNumber(name: string, isFolder: boolean, taken: Iterable<string>): number {
  const used = new Set([...taken].map(t => t.toLocaleLowerCase()))
  let n = 1
  while (used.has(numberedName(name, n, isFolder).toLocaleLowerCase())) n += 1
  return n
}

/** The row of an item made just now at `path`, drawn until the list answers with it or its name edit ends (a filter may leave it out). */
export function newItemRow(path: string, kind: NewItemKind): ListItem {
  const isFolder = kind.file === null
  return {
    path,
    name: path.slice(path.lastIndexOf('/') + 1),
    kind: kind.kind,
    folderish: isFolder,
    references: isFolder ? null : 0,
    description: '',
    problem: null,
    mountState: null,
    mountWhy: null,
    defaultState: null,
  }
}
