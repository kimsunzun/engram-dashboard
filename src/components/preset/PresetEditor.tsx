// The preset editor (PRD R21 · R59 / B15 — one shared component: the library right pane now, the agent preset slot and the block
//   window in step 13 ④). Top to bottom: the head (name · ● · "Used by N agents" · [↶] [↷] [Save]), the problem list, then the
//   six sections (presets · instructions · skills · hooks · settings · folders) drawn from the draft.
// Edits change only the in-memory draft (`presetDraft`); [Save] writes it with one `preset.save` (`useSavePreset`). An unsaved
//   draft is judged by a debounced `preset.check` — the problem list, the row marks and the conflict lines follow it; a clean
//   draft shows what `preset.get` said about the file. The draft goes when the editor unmounts (hold 23: no draft file, no prompt).
// `readOnly` (a built-in preset): no edits, no buttons and no `preset.check` (the daemon refuses a check of the built-in mount).
// An expanded preset row lists what that preset holds, read-only and flat, its own preset rows expandable in turn (SD34).
// The root carries `data-focus-scope="preset-editor"`: the presetEditor.* key commands act on the editor holding the focus.

import {
  createContext,
  useCallback,
  useContext,
  useEffect,
  useMemo,
  useRef,
  useState,
  type ReactNode,
} from 'react'
import { Redo2, Undo2, type LucideIcon } from 'lucide-react'

import type { PresetCheckArgs, ProblemRow } from '../../api/busTypes'
import { FOCUS_SCOPE_ATTR, PRESET_EDITOR_SCOPE } from '../../commands/focusScope'
import { t, type StringKey } from '../../i18n'
import { blockReasonText } from '../../lib/launchText'
import { kindIcon } from '../../slots/library/kindIcon'
import { usePresetCheck, usePresetGet } from '../../slots/library/libraryQueries'
import EditorRow from './EditorRow'
import EditorSection from './EditorSection'
import {
  applyEdit,
  canRedo,
  canUndo,
  currentId,
  currentLists,
  DRAFT_SECTIONS,
  entryArgs,
  isDirty,
  listsOf,
  loaded,
  markSaved,
  redo,
  TAGGED_SECTIONS,
  undo,
  type DraftEdit,
  type DraftEntry,
  type DraftLists,
  type DraftSection,
  type PresetDraft,
} from './presetDraft'
import { attachEditorKeys, registerPresetEditorCommands, type EditorKeyHandlers } from './presetEditorCommands'
import { folderItem, marksByRow, rowKey, splitKey, targetsOf, worstInside } from './presetProblems'
import { failureText } from './presetWords'
import ProblemList from './ProblemList'
import { useSavePreset } from './useSavePreset'

/** How long the draft rests before `preset.check` judges it. */
export const PRESET_CHECK_DELAY_MS = 300
/** How long a row's border flashes after a problem line took the person to it. */
export const ROW_FLASH_MS = 1000

/** The row a press selected — the insertion point for adds, and the row the detail card shows (piece B). */
export interface SelectedRow {
  key: string
  path: string
  section: DraftSection
  /** The expanded preset rows it sits under, outermost first; empty = the editor's own lists. */
  chain: string[]
  /** Its index in the draft's `section` list; `null` for a row inside an expanded preset. */
  index: number | null
}

export interface PresetEditorProps {
  /** The preset — a library path or `built-in/default`. */
  path: string
  /** Shows the preset without edits, buttons or `preset.check` (a built-in). */
  readOnly?: boolean
  /** The block window (step 13 ④): a row press only selects, no card opens. */
  noCard?: boolean
  /**
   * Draws the detail card of the selected row — piece B passes its `DetailFlyout` here. Called only when `noCard` is off and a
   * row is selected; absent = no card.
   */
  cardSlot?: (selected: SelectedRow) => ReactNode
}

const SECTION_TITLES = {
  presets: 'presetEditor.sectionPresets',
  instructions: 'presetEditor.sectionInstructions',
  skills: 'presetEditor.sectionSkills',
  hooks: 'presetEditor.sectionHooks',
  settings: 'presetEditor.sectionSettings',
  folders: 'presetEditor.sectionFolders',
} as const satisfies Record<DraftSection, StringKey>

const SECTION_ICONS: Record<DraftSection, LucideIcon> = {
  presets: kindIcon('Preset'),
  instructions: kindIcon('Instruction'),
  skills: kindIcon('Skill'),
  hooks: kindIcon('Hook'),
  settings: kindIcon('Settings'),
  folders: kindIcon('Folder'),
}

function lastPart(path: string): string {
  const parts = path.split('/')
  return parts[parts.length - 1] || path
}

function presetName(path: string): string {
  return lastPart(path).replace(/\.ya?ml$/i, '')
}

function keyOf(section: DraftSection, chain: readonly string[], path: string): string {
  return rowKey(chain, section === 'folders' ? folderItem(path) : path)
}

/** `value` once it has stayed the same for `ms`. */
function useDebounced<T>(value: T, ms: number): T {
  const [settled, setSettled] = useState(value)
  useEffect(() => {
    const id = setTimeout(() => setSettled(value), ms)
    return () => clearTimeout(id)
  }, [value, ms])
  return settled
}

/** What every row reads from the editor it sits in. */
interface RowView {
  readOnly: boolean
  marks: ReadonlyMap<string, ProblemRow[]>
  expanded: ReadonlySet<string>
  toggle: (key: string) => void
  selectedKey: string | null
  select: (row: SelectedRow) => void
  focusKey: string | null
  flashKey: string | null
  onFocused: (key: string) => void
  dispatch: (edit: DraftEdit) => void
}

const RowViewContext = createContext<RowView | null>(null)

function useRowView(): RowView {
  const view = useContext(RowViewContext)
  if (view === null) throw new Error('[PresetEditor] a row rendered outside its editor')
  return view
}

function ListRow({
  section,
  entry,
  chain,
  depth,
  index,
}: {
  section: DraftSection
  entry: DraftEntry
  chain: string[]
  depth: number
  index: number | null
}) {
  const view = useRowView()
  const key = keyOf(section, chain, entry.path)
  const expandable = section === 'presets'
  const expanded = expandable ? view.expanded.has(key) : undefined
  const name = section === 'folders' ? entry.path : lastPart(entry.path)
  return (
    <>
      <EditorRow
        rowKey={key}
        icon={SECTION_ICONS[section]}
        name={name}
        title={entry.path}
        depth={depth}
        tag={
          TAGGED_SECTIONS.has(section) && entry.backend !== null ? (
            <span className="shrink-0 rounded px-1 text-muted" style={{ border: '1px solid var(--border)' }}>
              {entry.backend}
            </span>
          ) : undefined
        }
        marks={view.marks.get(key) ?? []}
        inside={expandable && !expanded ? worstInside(view.marks, key) : null}
        expanded={expanded}
        selected={view.selectedKey === key}
        flashing={view.flashKey === key}
        focusRequested={view.focusKey === key}
        onFocused={() => view.onFocused(key)}
        onPress={() => {
          view.select({ key, path: entry.path, section, chain, index })
          if (expandable) view.toggle(key)
        }}
        onRemove={!view.readOnly && index !== null ? () => view.dispatch({ type: 'remove', section, index }) : undefined}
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
  return (
    <div role="list" aria-label={presetName(path)}>
      {DRAFT_SECTIONS.flatMap(section =>
        lists[section].map((entry, i) => (
          <ListRow key={`${section}:${i}`} section={section} entry={entry} chain={chain} depth={depth} index={null} />
        )),
      )}
    </div>
  )
}

/** The section a conflict line goes under: that of the first row it names at the top level. */
function conflictSection(row: ProblemRow, root: string, lists: DraftLists): DraftSection | null {
  for (const target of targetsOf(row, root)) {
    const { chain, item } = splitKey(target)
    if (chain.length > 0) return 'presets'
    const section = DRAFT_SECTIONS.find(s => lists[s].some(e => (s === 'folders' ? folderItem(e.path) : e.path) === item))
    if (section) return section
  }
  return null
}

const HEAD_BUTTON = 'rounded px-1 disabled:opacity-40 enabled:hover:bg-[var(--row-hover-bg)]'

export default function PresetEditor({ path, readOnly = false, noCard = false, cardSlot }: PresetEditorProps) {
  const rootRef = useRef<HTMLDivElement>(null)
  const get = usePresetGet(path)
  const [draft, setDraft] = useState<PresetDraft | null>(null)
  useEffect(() => {
    if (get.data) {
      const lists = listsOf(get.data)
      setDraft(d => loaded(d, path, lists))
    }
  }, [get.data, path])

  const dispatch = useCallback((edit: DraftEdit) => setDraft(d => (d ? applyEdit(d, edit) : d)), [])
  const { state: saveState, save } = useSavePreset(id => setDraft(d => (d ? markSaved(d, id) : d)))

  const dirty = draft !== null && isDirty(draft)
  const checkArgs = useMemo<PresetCheckArgs | null>(
    () => (draft !== null && isDirty(draft) ? { path: draft.path, ...entryArgs(currentLists(draft)) } : null),
    [draft],
  )
  const settledArgs = useDebounced(checkArgs, PRESET_CHECK_DELAY_MS)
  const check = usePresetCheck(dirty ? settledArgs : null)
  const source = dirty ? (check.data ?? get.data) : get.data
  const problems = useMemo(() => (source ? [...source.conflicts, ...source.problems] : []), [source])
  const marks = useMemo(() => marksByRow(problems, path), [problems, path])

  const [expanded, setExpanded] = useState<ReadonlySet<string>>(new Set())
  const [selected, setSelected] = useState<SelectedRow | null>(null)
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
  const pressProblem = (row: ProblemRow) => {
    const target = targetsOf(row, path)[0]
    const { chain } = splitKey(target)
    setExpanded(prev => {
      const next = new Set(prev)
      chain.forEach((preset, i) => next.add(rowKey(chain.slice(0, i), preset)))
      return next
    })
    setFocusKey(target)
  }

  const doSave = () => {
    if (readOnly || draft === null || !isDirty(draft)) return
    save({ id: currentId(draft), path: draft.path, lists: currentLists(draft) })
  }
  const keys = useRef<EditorKeyHandlers>({ undo() {}, redo() {}, save() {}, closeCard() {} })
  keys.current = {
    // A read-only editor never edits, so it has nothing to undo or redo.
    undo: () => setDraft(d => (d ? undo(d) : d)),
    redo: () => setDraft(d => (d ? redo(d) : d)),
    save: doSave,
    // Piece B: closes the detail card.
    closeCard: () => {},
  }
  useEffect(() => registerPresetEditorCommands(), [])
  useEffect(() => {
    const root = rootRef.current
    if (!root) return
    return attachEditorKeys(root, {
      undo: () => keys.current.undo(),
      redo: () => keys.current.redo(),
      save: () => keys.current.save(),
      closeCard: () => keys.current.closeCard(),
    })
  }, [])

  const rowView: RowView = {
    readOnly,
    marks,
    expanded,
    toggle,
    selectedKey: selected?.key ?? null,
    select: setSelected,
    focusKey,
    flashKey,
    onFocused,
    dispatch,
  }
  const name = presetName(path)
  const lists = draft ? currentLists(draft) : null
  const conflictLines: Record<DraftSection, string[]> = {
    presets: [],
    instructions: [],
    skills: [],
    hooks: [],
    settings: [],
    folders: [],
  }
  if (lists && source) {
    for (const conflict of source.conflicts) {
      const section = conflictSection(conflict, path, lists)
      if (section) conflictLines[section].push(blockReasonText(conflict))
    }
  }
  const agents = get.data?.agents

  return (
    <div
      ref={rootRef}
      {...{ [FOCUS_SCOPE_ATTR]: PRESET_EDITOR_SCOPE }}
      role="region"
      aria-label={t('presetEditor.editorLabel', { name })}
      // Focusable, so a press on empty space puts the focus in the editor's scope for its keys.
      tabIndex={-1}
      className="flex h-full min-h-0 flex-col gap-1 focus:outline-none"
    >
      <div className="flex shrink-0 items-center gap-1">
        <h2 className="truncate font-semibold">{name}</h2>
        {dirty ? (
          <span aria-label={t('presetEditor.unsaved')} title={t('presetEditor.unsaved')} style={{ color: 'var(--cue-unsaved)' }}>
            ●
          </span>
        ) : null}
        {agents !== undefined ? (
          <span className="shrink-0 truncate text-muted" style={{ fontSize: '11px' }}>
            {agents === 1 ? t('presetEditor.usedByOne') : t('presetEditor.usedBy', { n: String(agents) })}
          </span>
        ) : null}
        {!readOnly ? (
          <div className="ml-auto flex shrink-0 items-center gap-0.5">
            <button
              type="button"
              className={HEAD_BUTTON}
              aria-label={t('presetEditor.undo')}
              title={t('presetEditor.undo')}
              disabled={draft === null || !canUndo(draft)}
              onClick={() => keys.current.undo()}
            >
              <Undo2 size={14} aria-hidden="true" />
            </button>
            <button
              type="button"
              className={HEAD_BUTTON}
              aria-label={t('presetEditor.redo')}
              title={t('presetEditor.redo')}
              disabled={draft === null || !canRedo(draft)}
              onClick={() => keys.current.redo()}
            >
              <Redo2 size={14} aria-hidden="true" />
            </button>
            <button
              type="button"
              className={HEAD_BUTTON}
              title={t('presetEditor.saveTooltip')}
              disabled={!dirty}
              style={dirty ? { color: 'var(--accent)', border: '1px solid var(--accent)' } : { border: '1px solid var(--border)' }}
              onClick={doSave}
            >
              {t('presetEditor.save')}
            </button>
          </div>
        ) : null}
      </div>
      {saveState.status === 'saving' ? (
        <p role="status" className="shrink-0 text-muted">
          {t('presetEditor.saving')}
        </p>
      ) : null}
      {saveState.status === 'refused' ? (
        <p role="alert" className="shrink-0" style={{ color: 'var(--cue-warning)' }}>
          {t('presetEditor.saveFailed', { why: saveState.why })}
        </p>
      ) : null}
      {get.error ? (
        <p role="alert" className="shrink-0" style={{ color: 'var(--cue-warning)' }}>
          {t('presetEditor.readFailed', { why: failureText(get.error) })}
        </p>
      ) : null}
      {dirty && check.error ? (
        <p role="alert" className="shrink-0" style={{ color: 'var(--cue-warning)' }}>
          {t('presetEditor.checkFailed', { why: failureText(check.error) })}
        </p>
      ) : null}
      <ProblemList rows={problems} canPress={row => targetsOf(row, path).length > 0} onPress={pressProblem} />
      {lists ? (
        <RowViewContext.Provider value={rowView}>
          <div className="min-h-0 flex-1 overflow-auto">
            {DRAFT_SECTIONS.map(section => {
              const rows = lists[section].map((entry, index) => ({ entry, index }))
              // D2: skills are listed by name; the others in file order.
              if (section === 'skills') rows.sort((a, b) => lastPart(a.entry.path).localeCompare(lastPart(b.entry.path)))
              return (
                <EditorSection key={section} section={section} title={t(SECTION_TITLES[section])} conflicts={conflictLines[section]}>
                  {rows.map(({ entry, index }) => (
                    <ListRow key={`${section}:${index}`} section={section} entry={entry} chain={[]} depth={0} index={index} />
                  ))}
                </EditorSection>
              )
            })}
          </div>
        </RowViewContext.Provider>
      ) : null}
      {!noCard && selected !== null && cardSlot ? cardSlot(selected) : null}
    </div>
  )
}
