// The preset editor's view of a draft: the six lists of one preset as the person edits them, in the shared draft the shell holds
//   (one per preset — ADR-0522), with this view's own undo history (ui-rules R6). The shell is the draft's owner and performs every
//   save (ADR-0525); a view sends its lists as a whole on each change (`draft_write`) and takes the lists another view wrote from the
//   shell's notices — the last write wins (ui-rules R4). The binding to the shell is `presetDraftBinding.ts`; everything here is pure.
// The history holds every state the view showed — its own edits and the lists mirrored into it — so an undo steps back through what
//   that view showed; undo and redo are ordinary writes, a save does not clear it, and it ends when the editor unmounts.
// `dirty` = the lists differ from the shell's baseline by JSON equality of the wire shape (`entryArgs`), as the shell computes it.
// A structural reply (move, rename, relink, delete) rewrites every snapshot of the history by the shell's own rule (`mapLists`), so an
//   undo never writes an old path back.
// The daemon judges the draft (`preset.check`) and writes it (`preset.save`, through the shell); this module does not resolve,
//   validate or order anything beyond the edits themselves.

import type { LibraryStatusOk, PresetCheckArgs, PresetGetOk, PresetSaveArgs } from '../../api/busTypes'
import type { DraftSnapshot, MapNotice, MapRow, WireLists } from '../../api/presetDrafts'
import { pathKey } from '../../lib/libraryPath'

type PresetEntryArg = NonNullable<PresetSaveArgs['presets']>[number]

/** `library.status` `root_generation` — an agent edit under another one is refused (`root-generation-stale`). */
export type RootGeneration = LibraryStatusOk['root_generation']

/** The lists that hold library entries; `folders` holds absolute folders. */
export type EntrySection = 'presets' | 'instructions' | 'skills' | 'hooks' | 'settings'
export type DraftSection = EntrySection | 'folders'

/** The sections in the order the editor draws them (PRD R22: hooks after skills). */
export const DRAFT_SECTIONS: readonly DraftSection[] = ['presets', 'instructions', 'skills', 'hooks', 'settings', 'folders']

/** The sections whose entries carry a harness tag (`preset.save` refuses a tag on presets, settings and folders). */
export const TAGGED_SECTIONS: ReadonlySet<DraftSection> = new Set(['instructions', 'skills', 'hooks'])

/** One row of a list: a library path (or a folder for `folders`) and its harness tag — `null` = every harness. */
export interface DraftEntry {
  path: string
  backend: string | null
  /**
   * A settings row's field names as `preset.get` read its file — the backends it has settings for (ADR-0503 d5); absent = not
   * read (another list, a row added in this draft, or a file that did not read). Not part of the draft's edits or its save.
   */
  fields?: readonly string[]
}

export type DraftLists = Record<DraftSection, DraftEntry[]>

/**
 * The edits a person (or a later piece) makes, given to `PresetEditor`'s `dispatch`. Each one is one undo step.
 * - `add`: `entries` go after the first entry whose path is `after` (else at the end); a path the section already lists is
 *   skipped. Piece C (popover, ⇐) and piece E (folders) add through it.
 * - `remove`: the entry at `index` of `section` (indices are the draft's file order, not the drawn order).
 * - `move`: the entry at `from` to `to` within one section (piece D, ⋮⋮).
 * - `setTag`: the backend of the entry at `index` (instructions, skills and hooks; piece D, the tag chip).
 */
export type DraftEdit =
  | { type: 'add'; section: DraftSection; entries: DraftEntry[]; after?: string | null }
  | { type: 'remove'; section: DraftSection; index: number }
  | { type: 'move'; section: DraftSection; from: number; to: number }
  | { type: 'setTag'; section: DraftSection; index: number; backend: string | null }

/** The lists of a preset as `preset.get` answers it. */
export function listsOf(view: Pick<PresetGetOk, DraftSection>): DraftLists {
  // ADR-0448: the wire names the tag `harness`; the draft keeps it as `backend`.
  const entries = (rows: { path: string; harness?: string | null; fields?: string[] | null }[]) =>
    rows.map(r => ({ path: r.path, backend: r.harness ?? null, ...(r.fields != null ? { fields: r.fields } : {}) }))
  return {
    presets: entries(view.presets),
    instructions: entries(view.instructions),
    skills: entries(view.skills),
    hooks: entries(view.hooks),
    settings: entries(view.settings),
    folders: view.folders.map(f => ({ path: f.path, backend: null })),
  }
}

/**
 * The lists the shell holds (the wire shape `entryArgs` built) as the editor draws them. An absent or malformed list reads as empty
 * — the shell keeps only what a view wrote, so that would be a broken build, not data.
 */
export function listsFromWire(wire: WireLists): DraftLists {
  const items = (section: DraftSection): DraftEntry[] => {
    const raw = wire[section]
    if (!Array.isArray(raw)) return []
    const out: DraftEntry[] = []
    for (const item of raw) {
      if (typeof item === 'string') out.push({ path: item, backend: null })
      else if (item !== null && typeof item === 'object' && typeof (item as { path?: unknown }).path === 'string') {
        // ADR-0448: the stored wire shape names the tag `harness` (`entryArgs`).
        const { path, harness } = item as { path: string; harness?: unknown }
        out.push({ path, backend: typeof harness === 'string' ? harness : null })
      }
    }
    return out
  }
  return {
    presets: items('presets'),
    instructions: items('instructions'),
    skills: items('skills'),
    hooks: items('hooks'),
    settings: items('settings'),
    folders: items('folders'),
  }
}

function sameEntries(a: readonly DraftEntry[], b: readonly DraftEntry[]): boolean {
  return a.length === b.length && a.every((e, i) => e.path === b[i].path && e.backend === b[i].backend)
}

/** True when the two have the same entries in the same order. */
export function sameLists(a: DraftLists, b: DraftLists): boolean {
  return DRAFT_SECTIONS.every(section => sameEntries(a[section], b[section]))
}

/** JSON equality, as the shell compares a draft's `current` with its `baseline` (object fields in any order). */
export function sameJson(a: unknown, b: unknown): boolean {
  if (a === b) return true
  if (Array.isArray(a)) return Array.isArray(b) && a.length === b.length && a.every((v, i) => sameJson(v, b[i]))
  if (a === null || b === null || typeof a !== 'object' || typeof b !== 'object' || Array.isArray(b)) return false
  const ka = Object.keys(a)
  const kb = Object.keys(b)
  return ka.length === kb.length && ka.every(k => Object.prototype.hasOwnProperty.call(b, k) && sameJson((a as never)[k], (b as never)[k]))
}

function withSection(lists: DraftLists, section: DraftSection, entries: DraftEntry[]): DraftLists {
  return { ...lists, [section]: entries }
}

function edited(lists: DraftLists, edit: DraftEdit): DraftLists {
  const rows = lists[edit.section]
  switch (edit.type) {
    case 'add': {
      const present = new Set(rows.map(r => r.path))
      const fresh: DraftEntry[] = []
      for (const entry of edit.entries) {
        if (present.has(entry.path)) continue
        present.add(entry.path)
        fresh.push({ path: entry.path, backend: TAGGED_SECTIONS.has(edit.section) ? entry.backend : null })
      }
      const anchor = edit.after == null ? -1 : rows.findIndex(r => r.path === edit.after)
      const at = anchor < 0 ? rows.length : anchor + 1
      return withSection(lists, edit.section, [...rows.slice(0, at), ...fresh, ...rows.slice(at)])
    }
    case 'remove':
      return withSection(lists, edit.section, rows.filter((_, i) => i !== edit.index))
    case 'move': {
      const next = [...rows]
      const [moved] = next.splice(edit.from, 1)
      next.splice(edit.to, 0, moved)
      return withSection(lists, edit.section, next)
    }
    case 'setTag':
      return withSection(
        lists,
        edit.section,
        rows.map((r, i) => (i === edit.index ? { ...r, backend: edit.backend } : r)),
      )
  }
}

// ── Structural replies ─────────────────────────────────────────────────────────────────────────

/** `path` with its leading names `from` replaced by `to`; `null` = `path` is neither `from` nor under it (whole names only). */
function replacePrefix(path: string, from: string, to: string): string | null {
  const names = path.split('/')
  const want = from.split('/')
  if (want.length > names.length || want.some((name, i) => pathKey(name) !== pathKey(names[i]))) return null
  return [to, ...names.slice(want.length)].join('/')
}

/** Whether `path` is `folder` or lies under it. */
function within(path: string, folder: string): boolean {
  return replacePrefix(path, folder, '') !== null
}

function rowMaps(row: MapRow, path: string): string | null {
  if (row.exact) return pathKey(path) === pathKey(row.from) ? row.to : null
  return replacePrefix(path, row.from, row.to)
}

/** `path` after every row in order — each maps what the rows before made; `null` = it ends at the same spelling. */
function mappedPath(rows: readonly MapRow[], path: string): string | null {
  const next = rows.reduce((at, row) => rowMaps(row, at) ?? at, path)
  return next === path ? null : next
}

/**
 * The lists after a structural reply, by exactly the shell's rule (`src-tauri/src/preset_drafts/rewrite.rs` `rewrite_lists`,
 * which follows the daemon's `moved_lists`): per list, an item equal to or under a `removed` path, or equal to a `removedExact` one, goes
 * (judged on the path it had);
 * every other item's path follows `rows` in order (`exact` maps only the path itself, else what lies under it too, by whole names);
 * a list that changed keeps only the first place of each path. `folders` (plain strings on the wire) is never touched. Paths
 * compare as the daemon's path identity (`pathKey`). The same object when nothing changed.
 */
export function mapLists(lists: DraftLists, rows: readonly MapRow[], removed: readonly string[], removedExact: readonly string[]): DraftLists {
  let out: DraftLists | null = null
  for (const section of DRAFT_SECTIONS) {
    if (section === 'folders') continue
    const before = lists[section]
    const kept = before.filter(e => !removed.some(gone => within(e.path, gone)) && !removedExact.some(gone => pathKey(gone) === pathKey(e.path)))
    let changed = kept.length !== before.length
    const moved = kept.map(e => {
      const path = mappedPath(rows, e.path)
      if (path === null) return e
      changed = true
      return { ...e, path }
    })
    if (!changed) continue
    const seen = new Set<string>()
    out ??= { ...lists }
    out[section] = moved.filter(e => {
      const key = pathKey(e.path)
      if (seen.has(key)) return false
      seen.add(key)
      return true
    })
  }
  return out ?? lists
}

/** `path` after the keys a structural rewrite moved (`map.moved`, old → new); itself when it did not move. */
export function movedKey(path: string, map: Pick<MapNotice, 'moved'>): string {
  return map.moved.find(m => pathKey(m.from) === pathKey(path))?.to ?? path
}

// ── One view's draft ───────────────────────────────────────────────────────────────────────────

/** One editor's view of the shared draft. */
export interface ViewDraft {
  /** The key as the shell spells it (the answered path — two spellings of one preset are one draft). */
  path: string
  /** The highest entry `rev` this view has taken; 0 = none yet. */
  rev: number
  /** What the view showed, oldest first (R6); empty = not loaded yet. */
  history: DraftLists[]
  /** The index of the lists shown. */
  at: number
  /** The shell's baseline in the wire shape — what `dirty` and the check compare with; `null` = not loaded. */
  baseline: WireLists | null
  /** The file `rev` the shell's baseline was read or saved at (`base_rev`); a structural rewrite moves the baseline and leaves it. */
  baseRev: string | null
  /** A save of the draft is under way (any view's). */
  saving: boolean
  /** A save got no answer — the next one sends every list. */
  baselineUnknown: boolean
}

export function emptyView(path: string): ViewDraft {
  return { path, rev: 0, history: [], at: 0, baseline: null, baseRev: null, saving: false, baselineUnknown: false }
}

/** The lists shown; `null` = not loaded yet. */
export function shownLists(view: ViewDraft): DraftLists | null {
  return view.history[view.at] ?? null
}

/** Whether the lists shown differ from the shell's baseline (the shell's own rule — JSON equality of the wire shape). */
export function isDirty(view: ViewDraft): boolean {
  const shown = shownLists(view)
  return shown !== null && !sameJson(entryArgs(shown), view.baseline)
}

export function canUndo(view: ViewDraft): boolean {
  return view.at > 0
}

export function canRedo(view: ViewDraft): boolean {
  return view.at < view.history.length - 1
}

export function undo(view: ViewDraft): ViewDraft {
  return canUndo(view) ? { ...view, at: view.at - 1 } : view
}

export function redo(view: ViewDraft): ViewDraft {
  return canRedo(view) ? { ...view, at: view.at + 1 } : view
}

/** `lists` shown as a new step after the one shown (a redo tail is cut off); the same view when they equal what is shown. */
function shown(view: ViewDraft, lists: DraftLists): ViewDraft {
  const now = shownLists(view)
  if (now !== null && sameLists(now, lists)) return view
  const history = [...view.history.slice(0, view.at + 1), lists]
  return { ...view, history, at: history.length - 1 }
}

/** One edit as a new undo step. An edit that changes nothing, or a view not loaded, adds no step. */
export function applyEdit(view: ViewDraft, edit: DraftEdit): ViewDraft {
  const now = shownLists(view)
  return now === null ? view : shown(view, edited(now, edit))
}

/**
 * The view after an entry the shell answered or sent. Only an entry above the view's `rev` brings lists: its `current` becomes a new
 * step of the history when it differs from what is shown (`keepLists`: the view has an edit not yet written, which will win — only
 * the baseline is taken). `saving` follows an entry at the view's `rev` too (it changes without a `rev` change).
 */
export function takeEntry(view: ViewDraft, entry: DraftSnapshot, keepLists = false): ViewDraft {
  if (entry.rev < view.rev) return view
  if (entry.rev === view.rev) {
    return entry.saving === view.saving && entry.baseline_unknown === view.baselineUnknown
      ? view
      : { ...view, saving: entry.saving, baselineUnknown: entry.baseline_unknown }
  }
  const next = {
    ...view,
    path: entry.path,
    rev: entry.rev,
    baseline: entry.baseline,
    baseRev: entry.base_rev,
    saving: entry.saving,
    baselineUnknown: entry.baseline_unknown,
  }
  return entry.current === null || keepLists ? next : shown(next, listsFromWire(entry.current))
}

/**
 * The view after an entry that replaces what it shows whatever its `rev` — a revert's answer: the shell's `current` becomes a new step
 * when it differs from what is shown (an edit the shell never took goes with the revert).
 */
export function showEntry(view: ViewDraft, entry: DraftSnapshot): ViewDraft {
  const next = {
    ...view,
    path: entry.path,
    rev: Math.max(view.rev, entry.rev),
    baseline: entry.baseline,
    baseRev: entry.base_rev,
    saving: entry.saving,
    baselineUnknown: entry.baseline_unknown,
  }
  return entry.current === null ? next : shown(next, listsFromWire(entry.current))
}

/** Every snapshot of the history rewritten by a structural reply, and the key it moved to. The baseline comes with the shell's notice. */
export function applyMap(view: ViewDraft, map: Pick<MapNotice, 'mapping' | 'removed' | 'removed_exact' | 'moved'>): ViewDraft {
  const history = view.history.map(lists => mapLists(lists, map.mapping, map.removed, map.removed_exact))
  return { ...view, path: movedKey(view.path, map), history }
}

/**
 * The `preset.check` arguments of the lists shown: only the lists that differ from the baseline (every one while it is not known).
 * The daemon leaves an omitted list as it is, and keeps each entry it cannot model (a hook with an unknown backend word …) at its index
 * in a list sent (ADR-0523).
 */
export function checkArgs(view: ViewDraft): PresetCheckArgs | null {
  const lists = shownLists(view)
  if (lists === null) return null
  const args = entryArgs(lists)
  const changed = DRAFT_SECTIONS.filter(section => view.baseline === null || !sameJson(args[section], view.baseline[section]))
  return { path: view.path, ...Object.fromEntries(changed.map(section => [section, args[section]])) }
}

// ADR-0525: keep ONE item shape per list ({path, harness} tagged, null included · {path} · folder strings) — the shell's viewless check projects reads onto each list's first item (rewrite.rs project_read).
/** The entry lists as the shell stores them and `preset.save` / `preset.check` take them — a tag only where the section carries one. */
export function entryArgs(lists: DraftLists): Record<EntrySection, PresetEntryArg[]> & { folders: string[] } {
  const args = (section: EntrySection): PresetEntryArg[] =>
    lists[section].map(e => (TAGGED_SECTIONS.has(section) ? { path: e.path, harness: e.backend } : { path: e.path }))
  return {
    presets: args('presets'),
    instructions: args('instructions'),
    skills: args('skills'),
    hooks: args('hooks'),
    settings: args('settings'),
    folders: lists.folders.map(f => f.path),
  }
}
