// The rows the preset editor draws, shared by its two targets (`PresetEditor` — a preset, `AgentTargetEditor` — an agent): one
//   list row with its marks, the read-only rows of an expanded preset (SD34 — flat, its own preset rows expandable in turn, from
//   that preset's own `preset.get`), and the expansion · focus · flash state a problem line drives (G5).
// A row reads what it needs from the editor around it (`RowViewContext`); nothing here edits, saves or fetches beyond
//   `preset.get` of an expanded preset.

import { createContext, useCallback, useContext, useEffect, useState } from 'react'
import type { LucideIcon } from 'lucide-react'

import type { PresetGetOk, ProblemRow, ReasonRow } from '../../api/busTypes'
import { t } from '../../i18n'
import { lastPart, presetName } from '../../lib/libraryPath'
import { displayOsPath } from '../../lib/osPath'
import { kindIcon } from '../../slots/library/kindIcon'
import { usePresetGet } from '../../slots/library/libraryQueries'
import { RelinkButton, type PresetAdding } from './AddItemsPopover'
import type { DetailCard } from './DetailFlyout'
import EditorRow from './EditorRow'
import { DRAFT_SECTIONS, listsOf, TAGGED_SECTIONS, type DraftEdit, type DraftEntry, type DraftSection } from './presetDraft'
import { folderItem, rowKey, splitKey, stateProblem, worstInside } from './presetProblems'
import { failureText } from './presetWords'
import type { SelectedRow } from './PresetEditor'
import { ReorderHandle, useRowMoves } from './ReorderHandle'
import TagChip from './TagChip'
import { REORDER_SECTIONS } from './useSectionReorder'

/** How long a row's border flashes after a problem line took the person to it. */
export const ROW_FLASH_MS = 1000

export const SECTION_ICONS: Record<DraftSection, LucideIcon> = {
  presets: kindIcon('Preset'),
  instructions: kindIcon('Instruction'),
  skills: kindIcon('Skill'),
  hooks: kindIcon('Hook'),
  settings: kindIcon('Settings'),
  folders: kindIcon('Folder'),
}

export { presetName }

export function keyOf(section: DraftSection, chain: readonly string[], path: string): string {
  return rowKey(chain, section === 'folders' ? folderItem(path) : path)
}

/** Each entry's `state` from a `preset.get` answer, by section and path (the first place of a path). */
export function statesOf(read: PresetGetOk | undefined): Map<string, ReasonRow> {
  const states = new Map<string, ReasonRow>()
  if (read) {
    for (const section of ['presets', 'instructions', 'skills', 'hooks', 'settings'] as const) {
      for (const row of read[section]) {
        const key = keyOf(section, [], row.path)
        if (row.state && !states.has(`${section}:${key}`)) states.set(`${section}:${key}`, row.state)
      }
    }
  }
  return states
}

/** What the agent target adds to a row: the reason it is dimmed (an intended exclusion, SD24) and a launch notice's ⚠ (SD19). */
export interface RowNote {
  dimmed: string | null
  notice: string | null
}

/** What every row reads from the editor it sits in. */
export interface RowView {
  /** No tag change and no relink on any row. */
  readOnly: boolean
  /** The ⋮⋮ handle on the editor's own rows of an orderable section. */
  orderable: boolean
  marks: ReadonlyMap<string, ProblemRow[]>
  expanded: ReadonlySet<string>
  toggle: (key: string) => void
  selectedKey: string | null
  select: (row: SelectedRow) => void
  focusKey: string | null
  flashKey: string | null
  onFocused: (key: string) => void
  dispatch: (edit: DraftEdit) => void
  /** × on a row of the editor's own lists — it keeps the keyboard focus in the editor; `null` = no ×. */
  removeRow: ((section: DraftSection, index: number | null, key: string, path: string) => void) | null
  /** Piece B: a row's right-click menu and double-click (`DetailFlyout`). */
  gestures: DetailCard['gestures']
  /** Piece C: opens the relink popover of a not-found row; `null` in a read-only editor. */
  relink: PresetAdding['relink']
  relinkOpen: PresetAdding['relinkOpen']
  /** The agent target's dim reason and launch notice of the row `key`; absent = none (the preset target). */
  rowNote?: (section: DraftSection, entry: DraftEntry, key: string) => RowNote
  /** Whether a launch notice names a row under the preset row `key` — its collapsed mark counts it as a warning (SD37). */
  noticeInside?: (key: string) => boolean
}

export const RowViewContext = createContext<RowView | null>(null)

function useRowView(): RowView {
  const view = useContext(RowViewContext)
  if (view === null) throw new Error('[PresetEditor] a row rendered outside its editor')
  return view
}

export function ListRow({
  section,
  entry,
  chain,
  depth,
  index,
  state,
  label,
}: {
  section: DraftSection
  entry: DraftEntry
  chain: string[]
  depth: number
  /** Its index in the editor's own list; `null` for a row inside an expanded preset or a row the editor's list does not order. */
  index: number | null
  /** The entry's `state` from its preset's `preset.get` — its mark when no problem row names it. */
  state?: ReasonRow | null
  /** Shown instead of the path's last part, with a one-line description after it (`built-in/presets/default.yaml` in an agent — PRD R32). */
  label?: { name: string; description: string }
}) {
  const view = useRowView()
  const key = keyOf(section, chain, entry.path)
  const note = view.rowNote?.(section, entry, key)
  const dimmed = note?.dimmed ?? null
  // SD24: an intended exclusion is only dimmed — `preset.get`'s state (not found, …) is about every backend and gives it no mark.
  const marks = view.marks.get(key) ?? (state && dimmed === null ? [stateProblem(state, entry.path, chain)] : [])
  const expandable = section === 'presets'
  const expanded = expandable ? view.expanded.has(key) : undefined
  // A folder entry is an OS path, shown with the OS's separators; its key and every command keep it as stored.
  const name = label?.name ?? (section === 'folders' ? displayOsPath(entry.path) : lastPart(entry.path))
  const missing = marks.some(m => m.kind === 'missing')
  const inside = expandable && !expanded ? (worstInside(view.marks, key) ?? (view.noticeInside?.(key) ? 'warning' : null)) : null
  // Piece C: a not-found row of the editor's own lists gets [Relink] (R19); a folder entry has none (R22).
  const relink = view.relink
  const relinkButton =
    relink !== null && index !== null && section !== 'folders' && missing ? (
      <RelinkButton name={name} open={view.relinkOpen(section, entry.path)} onOpen={anchor => relink(section, entry.path, anchor)} />
    ) : null
  const removeRow = view.removeRow
  const moves = useRowMoves(section, view.orderable ? index : null, key)
  return (
    <>
      <EditorRow
        rowKey={key}
        icon={SECTION_ICONS[section]}
        name={name}
        description={label?.description}
        title={section === 'folders' ? name : entry.path}
        folder={section === 'folders'}
        depth={depth}
        // Piece D: the ⋮⋮ handle on the editor's own rows of an orderable section, and the harness tag chip (instructions · skills ·
        //   hooks) — it opens only on an editable row.
        handle={view.orderable && index !== null && REORDER_SECTIONS.has(section) ? <ReorderHandle section={section} index={index} /> : undefined}
        tag={
          TAGGED_SECTIONS.has(section) ? (
            <TagChip
              backend={entry.backend}
              name={name}
              path={entry.path}
              onChange={!view.readOnly && index !== null ? backend => view.dispatch({ type: 'setTag', section, index, backend }) : undefined}
            />
          ) : undefined
        }
        // Piece C: [Relink] right after "Not found" — the row reads "Not found · [Relink] ×".
        afterMissing={relinkButton ?? undefined}
        marks={marks}
        dimmed={dimmed}
        notice={dimmed === null ? (note?.notice ?? null) : null}
        inside={inside}
        expanded={expanded}
        selected={view.selectedKey === key}
        flashing={view.flashKey === key}
        focusRequested={view.focusKey === key}
        onFocused={() => view.onFocused(key)}
        {...view.gestures({ key, path: entry.path, section, chain, index }, missing, moves)}
        onPress={() => {
          view.select({ key, path: entry.path, section, chain, index })
          if (expandable) view.toggle(key)
        }}
        onRemove={removeRow !== null && chain.length === 0 ? () => removeRow(section, index, key, entry.path) : undefined}
      />
      {expanded ? <NestedRows path={entry.path} chain={[...chain, entry.path]} depth={depth + 1} /> : null}
    </>
  )
}

/** An expanded preset row: what that preset holds, flat and read-only, from its own `preset.get`. */
function NestedRows({ path, chain, depth }: { path: string; chain: string[]; depth: number }) {
  const read = usePresetGet(path)
  const indent = { paddingLeft: 4 + depth * 14 }
  if (read.error) {
    return (
      <p className="px-1" style={{ ...indent, color: 'var(--cue-warning)' }}>
        {t('presetEditor.readFailed', { why: failureText(read.error) })}
      </p>
    )
  }
  if (!read.data) {
    return (
      <p className="px-1 text-muted" style={indent}>
        {t('presetEditor.loading')}
      </p>
    )
  }
  const lists = listsOf(read.data)
  const states = statesOf(read.data)
  return (
    <div role="list" aria-label={presetName(path)}>
      {DRAFT_SECTIONS.flatMap(section =>
        lists[section].map((entry, i) => (
          <ListRow
            key={`${section}:${i}`}
            section={section}
            entry={entry}
            chain={chain}
            depth={depth}
            index={null}
            state={states.get(`${section}:${keyOf(section, [], entry.path)}`)}
          />
        )),
      )}
    </div>
  )
}

export interface RowFocus {
  expanded: ReadonlySet<string>
  toggle: (key: string) => void
  focusKey: string | null
  flashKey: string | null
  onFocused: (key: string) => void
  /** A problem line pressed (G5): expands the preset rows the row `key` sits under, then that row scrolls into view, takes the focus and flashes. */
  goTo: (key: string) => void
  /** A relink re-pointed rows (old path → new): the expanded rows and the asked focus follow the paths in their keys. */
  renameKeys: (paths: ReadonlyMap<string, string>) => void
}

/** The expanded preset rows of one editor and the focus · flash a problem line asks of a row. */
export function useRowFocus(): RowFocus {
  const [expanded, setExpanded] = useState<ReadonlySet<string>>(new Set())
  const [focusKey, setFocusKey] = useState<string | null>(null)
  const [flashKey, setFlashKey] = useState<string | null>(null)
  useEffect(() => {
    if (flashKey === null) return
    const id = setTimeout(() => setFlashKey(null), ROW_FLASH_MS)
    return () => clearTimeout(id)
  }, [flashKey])

  const toggle = useCallback(
    (key: string) =>
      setExpanded(prev => {
        const next = new Set(prev)
        if (!next.delete(key)) next.add(key)
        return next
      }),
    [],
  )
  const onFocused = useCallback((key: string) => {
    setFocusKey(null)
    setFlashKey(key)
  }, [])
  const goTo = useCallback((key: string) => {
    const { chain } = splitKey(key)
    setExpanded(prev => {
      const next = new Set(prev)
      chain.forEach((preset, i) => next.add(rowKey(chain.slice(0, i), preset)))
      return next
    })
    setFocusKey(key)
  }, [])
  const renameKeys = useCallback((paths: ReadonlyMap<string, string>) => {
    const rename = (key: string) => {
      const { chain, item } = splitKey(key)
      return rowKey(
        chain.map(preset => paths.get(preset) ?? preset),
        paths.get(item) ?? item,
      )
    }
    setExpanded(prev => new Set([...prev].map(rename)))
    setFocusKey(prev => (prev === null ? null : rename(prev)))
    setFlashKey(prev => (prev === null ? null : rename(prev)))
  }, [])
  return { expanded, toggle, focusKey, flashKey, onFocused, goTo, renameKeys }
}
