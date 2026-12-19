// The preset editor's draft: the six lists of one preset as a person edits them before [Save], with an undo history of whole
//   snapshots and the marker of the snapshot that matches the file. One plain, serialisable object keyed by its preset path, so a
//   later draft store can persist it (hold 23 — not built: the draft lives only in the editor's memory and goes when it unmounts).
// Every function here returns a new draft and never changes the one it is given; `createDraft` also takes a fresh instance number.
// The draft also holds the lists the file has now (`file` — the last `preset.get` / `preset.save` answer) and the root generation its
//   path was read under (`generation`, bound by the editor): the saved marker names the snapshot equal to `file`. A save or check
//   sends only the lists the person changed since `base` — the snapshot last in step with the file — so the daemon leaves the others as
//   they are, also when the file changed outside this editor meanwhile (ADR-0523).
// The daemon judges the draft (`preset.check`) and writes it (`preset.save`); this module does not resolve, validate or order
//   anything beyond the edits themselves.

import type { LibraryStatusOk, PresetCheckArgs, PresetGetOk, PresetSaveArgs } from '../../api/busTypes'

type PresetEntryArg = NonNullable<PresetSaveArgs['presets']>[number]

/** `library.status` `root_generation` — a save under another one is refused (`root-generation-stale`). */
export type RootGeneration = LibraryStatusOk['root_generation']

/** The lists that hold library entries; `folders` holds absolute folders. */
export type EntrySection = 'presets' | 'instructions' | 'skills' | 'hooks' | 'settings'
export type DraftSection = EntrySection | 'folders'

/** The sections in the order the editor draws them (PRD R22: hooks after skills). */
export const DRAFT_SECTIONS: readonly DraftSection[] = ['presets', 'instructions', 'skills', 'hooks', 'settings', 'folders']

/** The sections whose entries carry a backend tag (`preset.save` refuses a tag on presets, settings and folders). */
export const TAGGED_SECTIONS: ReadonlySet<DraftSection> = new Set(['instructions', 'skills', 'hooks'])

/** One row of a list: a library path (or a folder for `folders`) and its backend tag — `null` = every backend. */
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

interface Snapshot {
  /** Unique within the draft — a save names the snapshot it sent by this. */
  id: number
  lists: DraftLists
}

export interface PresetDraft {
  /** Unique per draft started — a save reply is matched to the draft it was sent from, not only to a snapshot id. */
  instance: number
  /** The preset the draft saves to — re-keyed when a move or rename reply names it. */
  path: string
  /** The lists the file has, as last read or saved. */
  file: DraftLists
  /**
   * The lists the person's edits are measured against — the draft's start, the snapshot last saved, or the snapshot a read found
   * equal to the file. A read that matches no snapshot (an outside change under unsaved edits) leaves it, so a list the person did
   * not touch is still not sent.
   */
  base: DraftLists
  /**
   * The root generation the preset was last read under — a read sent after the `library.status` answer that gave it, so the read
   * went through the mounts that generation names; `null` = none such yet, and [Save] waits.
   */
  generation: RootGeneration | null
  snapshots: Snapshot[]
  /** The index of the snapshot shown. */
  at: number
  /** The id of the snapshot that matches the file; `null` = none in the history does. */
  savedId: number | null
  nextId: number
}

/**
 * The edits a person (or a later piece) makes, given to `PresetEditor`'s `dispatch`. Each one but `applyPathMap` is one undo step.
 * - `add`: `entries` go after the first entry whose path is `after` (else at the end); a path the section already lists is
 *   skipped. Piece C (popover, ⇐) and piece E (folders) add through it.
 * - `remove`: the entry at `index` of `section` (indices are the draft's file order, not the drawn order).
 * - `move`: the entry at `from` to `to` within one section (piece D, ⋮⋮).
 * - `setTag`: the backend of the entry at `index` (instructions, skills and hooks; piece D, the tag chip).
 * - `applyPathMap`: a relink, move, rename or delete reply this window received — see [`applyPathMap`].
 */
export type DraftEdit =
  | { type: 'add'; section: DraftSection; entries: DraftEntry[]; after?: string | null }
  | { type: 'remove'; section: DraftSection; index: number }
  | { type: 'move'; section: DraftSection; from: number; to: number }
  | { type: 'setTag'; section: DraftSection; index: number; backend: string | null }
  | { type: 'applyPathMap'; map: Readonly<Record<string, string>>; removed?: readonly string[] }

/** The lists of a preset as `preset.get` / `preset.save` answer it. */
export function listsOf(view: Pick<PresetGetOk, DraftSection>): DraftLists {
  const entries = (rows: { path: string; backend?: string | null; fields?: string[] | null }[]) =>
    rows.map(r => ({ path: r.path, backend: r.backend ?? null, ...(r.fields != null ? { fields: r.fields } : {}) }))
  return {
    presets: entries(view.presets),
    instructions: entries(view.instructions),
    skills: entries(view.skills),
    hooks: entries(view.hooks),
    settings: entries(view.settings),
    folders: view.folders.map(f => ({ path: f.path, backend: null })),
  }
}

let instances = 0

export function createDraft(path: string, lists: DraftLists, generation: RootGeneration | null = null): PresetDraft {
  return { instance: ++instances, path, file: lists, base: lists, generation, snapshots: [{ id: 0, lists }], at: 0, savedId: 0, nextId: 1 }
}

/** The draft under `generation` — the one a read or save of it went through; `null` = none known (a new one is being read). */
export function bound(draft: PresetDraft, generation: RootGeneration | null): PresetDraft {
  return draft.generation === generation ? draft : { ...draft, generation }
}

export function currentLists(draft: PresetDraft): DraftLists {
  return draft.snapshots[draft.at].lists
}

/** The id of the snapshot shown — the number a save sends and its reply is matched against. */
export function currentId(draft: PresetDraft): number {
  return draft.snapshots[draft.at].id
}

export function isDirty(draft: PresetDraft): boolean {
  return draft.savedId !== currentId(draft)
}

export function canUndo(draft: PresetDraft): boolean {
  return draft.at > 0
}

export function canRedo(draft: PresetDraft): boolean {
  return draft.at < draft.snapshots.length - 1
}

export function undo(draft: PresetDraft): PresetDraft {
  return canUndo(draft) ? { ...draft, at: draft.at - 1 } : draft
}

export function redo(draft: PresetDraft): PresetDraft {
  return canRedo(draft) ? { ...draft, at: draft.at + 1 } : draft
}

/**
 * A save of snapshot `id` with the lists `sent` succeeded: that snapshot now matches the file and the edits are measured from it.
 * The history is kept (undo goes back past the save, and the ● comes back); when `id` is no longer in the history (an edit after an
 * undo cut it off), no snapshot matches the file and the edits are measured from the old base with the sent lists in it.
 */
export function markSaved(draft: PresetDraft, id: number, sent: PresetCheckArgs): PresetDraft {
  const saved = draft.snapshots.find(s => s.id === id)
  if (saved) return { ...draft, savedId: id, file: saved.lists, base: saved.lists }
  const base = { ...draft.base }
  for (const section of DRAFT_SECTIONS) {
    const list = sent[section]
    if (list == null) continue
    base[section] = list.map(entry =>
      typeof entry === 'string' ? { path: entry, backend: null } : { path: entry.path, backend: entry.backend ?? null },
    )
  }
  return { ...draft, savedId: null, base }
}

function sameEntries(a: readonly DraftEntry[], b: readonly DraftEntry[]): boolean {
  return a.length === b.length && a.every((e, i) => e.path === b[i].path && e.backend === b[i].backend)
}

/** True when the two have the same entries in the same order. */
export function sameLists(a: DraftLists, b: DraftLists): boolean {
  return DRAFT_SECTIONS.every(section => sameEntries(a[section], b[section]))
}

function withSection(lists: DraftLists, section: DraftSection, entries: DraftEntry[]): DraftLists {
  return { ...lists, [section]: entries }
}

function edited(lists: DraftLists, edit: Exclude<DraftEdit, { type: 'applyPathMap' }>): DraftLists {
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

/**
 * The rows of every snapshot rewritten by a reply's old → new map, the rows of a `removed` path dropped, and within one list only
 * the first place of a path kept (the daemon's rewrite keeps the first place too). Every snapshot is rewritten — the file was
 * rewritten by the same reply, so an undo must not bring the old path back and the saved marker stays where it is. The draft's own
 * path follows the map (a move or rename of the open preset re-keys the save target). The snapshots get new ids, so the reply of a
 * save sent before the rewrite matches none and leaves the ●.
 * Paths are compared as exact strings; the daemon's `same_path` (platform `path_key.rs`) may fold more — unverified here.
 */
export function applyPathMap(draft: PresetDraft, map: Readonly<Record<string, string>>, removed: readonly string[] = []): PresetDraft {
  const gone = new Set(removed)
  const rewrite = (lists: DraftLists): DraftLists => {
    const out = {} as DraftLists
    for (const section of DRAFT_SECTIONS) {
      const seen = new Set<string>()
      out[section] = []
      for (const entry of lists[section]) {
        if (gone.has(entry.path)) continue
        const path = map[entry.path] ?? entry.path
        if (seen.has(path)) continue
        seen.add(path)
        out[section].push(path === entry.path ? entry : { ...entry, path })
      }
    }
    return out
  }
  let nextId = draft.nextId
  const ids = new Map<number, number>()
  const snapshots = draft.snapshots.map(s => {
    const id = nextId++
    ids.set(s.id, id)
    return { id, lists: rewrite(s.lists) }
  })
  return {
    instance: draft.instance,
    path: map[draft.path] ?? draft.path,
    file: rewrite(draft.file),
    base: rewrite(draft.base),
    generation: draft.generation,
    snapshots,
    at: draft.at,
    savedId: draft.savedId === null ? null : (ids.get(draft.savedId) ?? null),
    nextId,
  }
}

/**
 * The draft after the file was read (or a save answered) with `lists`: a first answer starts the draft; a clean draft whose lists
 * differ (the file changed outside this editor) starts afresh, its history dropped; an unsaved draft keeps its edits (no banner —
 * the next save overwrites the lists the person changed, last save wins) and its saved marker and its base move to the snapshot equal
 * to the file — the one shown first — or the marker to none and the base stays. The generation stays as it was: only the editor knows
 * which `library.status` answer a read pairs with (`bound`).
 */
export function loaded(draft: PresetDraft | null, path: string, lists: DraftLists): PresetDraft {
  if (draft === null || (!isDirty(draft) && !sameLists(currentLists(draft), lists))) {
    return createDraft(path, lists, draft?.generation ?? null)
  }
  const shown = draft.snapshots[draft.at]
  const match = sameLists(shown.lists, lists) ? shown : [...draft.snapshots].reverse().find(s => sameLists(s.lists, lists))
  const savedId = match ? match.id : null
  const base = match ? match.lists : draft.base
  if (savedId === draft.savedId && base === draft.base && sameLists(draft.file, lists)) return draft
  return { ...draft, savedId, file: lists, base }
}

/** One edit as a new undo step after the snapshot shown (a redo tail is cut off). An edit that changes nothing adds no step. */
export function applyEdit(draft: PresetDraft, edit: DraftEdit): PresetDraft {
  if (edit.type === 'applyPathMap') return applyPathMap(draft, edit.map, edit.removed)
  const before = currentLists(draft)
  const lists = edited(before, edit)
  if (sameLists(before, lists)) return draft
  const snapshots = [...draft.snapshots.slice(0, draft.at + 1), { id: draft.nextId, lists }]
  const savedId = draft.savedId !== null && snapshots.some(s => s.id === draft.savedId) ? draft.savedId : null
  return { ...draft, snapshots, at: snapshots.length - 1, savedId, nextId: draft.nextId + 1 }
}

/**
 * The `preset.check` arguments of the snapshot shown: only the lists the person changed (they differ from `base`). The daemon leaves
 * an omitted list as it is, and keeps each entry it cannot model (a hook with an unknown backend word …) at its index in a list sent
 * (ADR-0523).
 */
export function checkArgs(draft: PresetDraft): PresetCheckArgs {
  const lists = currentLists(draft)
  const args = entryArgs(lists)
  const changed = DRAFT_SECTIONS.filter(section => !sameEntries(lists[section], draft.base[section]))
  return { path: draft.path, ...Object.fromEntries(changed.map(section => [section, args[section]])) }
}

/** The `preset.save` arguments of the snapshot shown: `checkArgs` under `generation` — a stale one is refused, nothing written. */
export function saveArgs(draft: PresetDraft, generation: RootGeneration): PresetSaveArgs {
  return { ...checkArgs(draft), root_generation: generation }
}

/** The entry lists as `preset.save` / `preset.check` take them — a tag only where the section carries one. */
export function entryArgs(lists: DraftLists): Record<EntrySection, PresetEntryArg[]> & { folders: string[] } {
  const args = (section: EntrySection): PresetEntryArg[] =>
    lists[section].map(e => (TAGGED_SECTIONS.has(section) ? { path: e.path, backend: e.backend } : { path: e.path }))
  return {
    presets: args('presets'),
    instructions: args('instructions'),
    skills: args('skills'),
    hooks: args('hooks'),
    settings: args('settings'),
    folders: lists.folders.map(f => f.path),
  }
}
