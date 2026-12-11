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
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
  type ReactNode,
} from 'react'
import { Redo2, Undo2, X, type LucideIcon } from 'lucide-react'

import { agentClient } from '../../api/clientFactory'
import type { PresetCheckArgs, PresetGetOk, ProblemRow, ReasonRow } from '../../api/busTypes'
import { FOCUS_SCOPE_ATTR, PRESET_EDITOR_SCOPE } from '../../commands/focusScope'
import { t } from '../../i18n'
import { blockReasonText, escapeControls } from '../../lib/launchText'
import { lastPart } from '../../lib/libraryPath'
import { reasonCode } from '../../lib/refusalCode'
import { kindIcon } from '../../slots/library/kindIcon'
import { putPresetView, useLibraryStatus, usePresetCheck, usePresetGet } from '../../slots/library/libraryQueries'
import { useConfirm } from '../ui/ConfirmDialog'
import { useDetailCard, type DetailCard } from './DetailFlyout'
import EditorRow from './EditorRow'
import EditorSection from './EditorSection'
import FolderSection from './FolderSection'
import {
  applyEdit,
  bound,
  canRedo,
  canUndo,
  checkArgs as draftCheckArgs,
  currentId,
  currentLists,
  DRAFT_SECTIONS,
  isDirty,
  listsOf,
  loaded,
  markSaved,
  redo,
  saveArgs,
  TAGGED_SECTIONS,
  undo,
  type DraftEdit,
  type DraftEntry,
  type DraftLists,
  type DraftSection,
  type PresetDraft,
  type RootGeneration,
} from './presetDraft'
import { attachEditorKeys, registerPresetEditorCommands, type EditorKeyHandlers } from './presetEditorCommands'
import { folderItem, marksByRow, rowKey, splitKey, stateProblem, targetsOf, unmodeledRows, worstInside } from './presetProblems'
import { failureText, listTitle, SECTION_TITLES } from './presetWords'
import ProblemList from './ProblemList'
import { useSavePreset, type SaveRequest } from './useSavePreset'
// Piece C: the add routes — the "+" popover, ⇐ and [Relink].
import { RelinkButton, usePresetAdding, type PresetAdding } from './AddItemsPopover'
// Piece D: ⋮⋮ order and the backend tag chip.
import { ReorderHandle, ReorderScope } from './ReorderHandle'
import TagChip from './TagChip'
import { REORDER_SECTIONS } from './useSectionReorder'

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
  /**
   * The preset — a library path or `built-in/default`. A host keys the editor by it (`key={path}`): the draft belongs to the
   * preset it was started for, and another path must start a fresh editor.
   */
  path: string
  /** Shows the preset without edits, buttons or `preset.check` (a built-in). */
  readOnly?: boolean
  /** The block window (step 13 ④): a row press only selects, no card opens. */
  noCard?: boolean
  /** Draws the open detail card instead of `DetailFlyout`; called only when `noCard` is off and a row's card is open. */
  cardSlot?: (selected: SelectedRow) => ReactNode
}

const SECTION_ICONS: Record<DraftSection, LucideIcon> = {
  presets: kindIcon('Preset'),
  instructions: kindIcon('Instruction'),
  skills: kindIcon('Skill'),
  hooks: kindIcon('Hook'),
  settings: kindIcon('Settings'),
  folders: kindIcon('Folder'),
}

function presetName(path: string): string {
  return lastPart(path).replace(/\.ya?ml$/i, '')
}

function keyOf(section: DraftSection, chain: readonly string[], path: string): string {
  return rowKey(chain, section === 'folders' ? folderItem(path) : path)
}

/** Each entry's `state` from a `preset.get` answer, by section and path (the first place of a path). */
function statesOf(read: PresetGetOk | undefined): Map<string, ReasonRow> {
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

/** `value` once it has stayed the same for `ms`; `null` passes at once (no stale value waits behind it). */
function useDebounced<T>(value: T | null, ms: number): T | null {
  const [settled, setSettled] = useState(value)
  useEffect(() => {
    if (value === null) {
      setSettled(null)
      return
    }
    const id = setTimeout(() => setSettled(value), ms)
    return () => clearTimeout(id)
  }, [value, ms])
  return value === null ? null : settled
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
  /** × — removes the row and keeps the keyboard focus in the editor. */
  removeRow: (section: DraftSection, index: number, key: string) => void
  /** Piece B: a row's right-click menu and double-click (`DetailFlyout`). */
  gestures: DetailCard['gestures']
  /** Piece C: opens the relink popover of a not-found row; `null` in a read-only editor. */
  relink: PresetAdding['relink']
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
  state,
}: {
  section: DraftSection
  entry: DraftEntry
  chain: string[]
  depth: number
  index: number | null
  /** The entry's `state` from its preset's `preset.get` — its mark when no problem row names it. */
  state?: ReasonRow | null
}) {
  const view = useRowView()
  const key = keyOf(section, chain, entry.path)
  const marks = view.marks.get(key) ?? (state ? [stateProblem(state, entry.path, chain)] : [])
  const expandable = section === 'presets'
  const expanded = expandable ? view.expanded.has(key) : undefined
  const name = section === 'folders' ? entry.path : lastPart(entry.path)
  // Piece C: a not-found row of the editor's own lists gets [Relink] (R19); a folder entry has none (R22).
  const relink = view.relink
  const relinkButton =
    relink !== null && index !== null && section !== 'folders' && marks.some(m => m.kind === 'missing') ? (
      <RelinkButton name={name} onOpen={anchor => relink(section, entry.path, anchor)} />
    ) : null
  return (
    <>
      <EditorRow
        rowKey={key}
        icon={SECTION_ICONS[section]}
        name={name}
        title={entry.path}
        folder={section === 'folders'}
        depth={depth}
        // Piece D: the ⋮⋮ handle on the editor's own rows of an orderable section, and the backend tag chip (instructions · skills ·
        //   hooks) — it opens only on an editable row.
        handle={!view.readOnly && index !== null && REORDER_SECTIONS.has(section) ? <ReorderHandle section={section} index={index} /> : undefined}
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
        inside={expandable && !expanded ? worstInside(view.marks, key) : null}
        expanded={expanded}
        selected={view.selectedKey === key}
        flashing={view.flashKey === key}
        focusRequested={view.focusKey === key}
        onFocused={() => view.onFocused(key)}
        {...view.gestures({ key, path: entry.path, section, chain, index })}
        onPress={() => {
          view.select({ key, path: entry.path, section, chain, index })
          if (expandable) view.toggle(key)
        }}
        onRemove={!view.readOnly && index !== null ? () => view.removeRow(section, index, key) : undefined}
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

/** `row` with its index found again by key in the editor's own lists; `null` when its row is not there. Inner rows as they are. */
export function validSelection(row: SelectedRow | null, lists: DraftLists | null): SelectedRow | null {
  if (row === null || row.index === null || lists === null) return row
  const entries = lists[row.section]
  const at = entries[row.index]
  if (at && keyOf(row.section, row.chain, at.path) === row.key) return row
  const index = entries.findIndex(e => keyOf(row.section, row.chain, e.path) === row.key)
  return index < 0 ? null : { ...row, index }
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
  const statusGeneration = useLibraryStatus().data?.root_generation ?? null
  const [draft, setDraft] = useState<PresetDraft | null>(null)
  useEffect(() => {
    if (get.data) {
      const lists = listsOf(get.data)
      setDraft(d => loaded(d, path, lists))
    }
  }, [get.data, path])
  // The draft's root generation — a save under another one is refused rather than written through changed mounts. It pairs only
  //   with a read sent after the `library.status` answer that gave it (a read already out may have gone through the mounts as they
  //   were), so each new generation unbinds the draft (Save waits) and reads the preset again; that answer goes into the query data —
  //   a read sent before it answers it too — and binds the draft, clean or dirty. When that read fails, it is sent again after the
  //   next answer of the regular read (a library trigger), so one failure does not leave Save off until the editor is reopened.
  const [pairError, setPairError] = useState<unknown>(null)
  const pairErrorRef = useRef<unknown>(null)
  pairErrorRef.current = pairError
  const [pairTry, setPairTry] = useState(0)
  useEffect(() => {
    if (pairErrorRef.current !== null) setPairTry(n => n + 1)
  }, [get.dataUpdatedAt])
  useEffect(() => {
    if (readOnly || statusGeneration === null) return
    let live = true
    setDraft(d => (d ? bound(d, null) : d))
    agentClient.busCommand('preset.get', { path }).then(
      answer => {
        if (!live) return
        setPairError(null)
        putPresetView(answer)
        setDraft(d => bound(loaded(d, path, listsOf(answer)), statusGeneration))
      },
      (e: unknown) => {
        if (!live) return
        console.error(`[PresetEditor] preset.get under a new root generation failed: ${escapeControls(String(e))}`)
        setPairError(e)
      },
    )
    return () => {
      live = false
    }
  }, [statusGeneration, path, readOnly, pairTry])

  // The draft's one edit entrance — rows, sections and the pieces' parts.
  const dispatch = useCallback((edit: DraftEdit) => setDraft(d => (d ? applyEdit(d, edit) : d)), [])
  const { state: saveState, save, dismiss: dismissSaveFailure } = useSavePreset(request =>
    setDraft(d => (d && d.instance === request.instance ? bound(markSaved(d, request.id), request.generation) : d)),
  )

  const dirty = draft !== null && isDirty(draft)
  const checkArgs = useMemo<PresetCheckArgs | null>(() => (draft !== null && isDirty(draft) ? draftCheckArgs(draft) : null), [draft])
  const settledArgs = useDebounced(checkArgs, PRESET_CHECK_DELAY_MS)
  const check = usePresetCheck(settledArgs)
  // A check counts only for a settled unsaved draft — the cache would otherwise show the last check of an earlier draft.
  const source = settledArgs !== null ? (check.data ?? get.data) : get.data
  const states = useMemo(() => statesOf(get.data), [get.data])
  const problems = useMemo(() => (source ? [...source.conflicts, ...source.problems] : []), [source])
  const marks = useMemo(() => marksByRow(problems, path), [problems, path])

  const [expanded, setExpanded] = useState<ReadonlySet<string>>(new Set())
  const [chosen, setSelected] = useState<SelectedRow | null>(null)
  // The selection stays valid across remove, undo and a reload: re-indexed by its key, dropped while its row is gone.
  const selected = useMemo(() => validSelection(chosen, draft ? currentLists(draft) : null), [chosen, draft])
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

  // What a save sent later builds from — a confirmation's answer, a stale refusal's retry: the editor as it is then.
  const latest = useRef({ draft, read: get.data })
  latest.current = { draft, read: get.data }
  const confirm = useConfirm()
  // Saves the draft as it is now under `generation` — its own, or the one re-read after a stale refusal. A save replaces each list
  //   it sends whole (ADR-0338): when the file holds entries this editor cannot show in such a list, the person confirms dropping
  //   them first — until the daemon takes each list as optional.
  const saveUnder = (generation: RootGeneration) => {
    const now = latest.current.draft
    if (readOnly || now === null || !isDirty(now)) return
    const request: SaveRequest = { instance: now.instance, id: currentId(now), generation, args: saveArgs(now, generation) }
    const sent = new Set<string>(DRAFT_SECTIONS.filter(section => section in request.args))
    const dropped = unmodeledRows(latest.current.read?.problems ?? [], path, sent)
    if (dropped.length === 0) {
      send(request)
      return
    }
    void confirm
      .ask({
        testId: 'preset-drop-unmodeled',
        title:
          dropped.length === 1 ? t('presetEditor.dropTitleOne') : t('presetEditor.dropTitle', { n: String(dropped.length) }),
        body: (
          <>
            <p>{t('presetEditor.dropBody')}</p>
            <ul>
              {dropped.map((row, i) => (
                <li key={i}>
                  {t('presetEditor.dropLine', {
                    list: listTitle((row.args as { list?: unknown }).list),
                    line: blockReasonText(row),
                  })}
                </li>
              ))}
            </ul>
          </>
        ),
        confirmLabel: t('presetEditor.dropConfirm'),
        danger: true,
      })
      .then(answer => {
        if (answer === 'confirm') send(request)
      })
  }
  // A stale refusal of a draft still unsaved: the mounts changed since the preset was read. The person may save it as it is now,
  //   under the generation `library.status` gives now; Cancel keeps the draft.
  const send = (request: SaveRequest) => {
    void save(request).then(outcome => {
      const now = latest.current.draft
      if (outcome.status !== 'failed' || reasonCode(outcome.error) !== 'root-generation-stale' || now === null || !isDirty(now)) {
        return
      }
      void confirm
        .ask({
          testId: 'preset-save-stale',
          title: t('presetEditor.staleTitle', { path: now.path }),
          body: t('presetEditor.staleBody'),
          confirmLabel: t('presetEditor.staleConfirm'),
        })
        .then(answer => {
          if (answer !== 'confirm') return
          agentClient.busCommand('library.status', {}).then(
            status => saveUnder(status.root_generation),
            (e: unknown) => console.error(`[PresetEditor] library.status failed: ${escapeControls(String(e))}`),
          )
        })
    })
  }
  // [Save] and Ctrl+S — off while a save is out and until the draft has a generation.
  const doSave = () => {
    if (!saveState.saving && draft !== null && draft.generation !== null) saveUnder(draft.generation)
  }
  // × takes its row away — the focus, were it on that row, would fall to <body> and the editor's keys with it: it goes to the row
  //   now at the same place (the one before, for the last row), else the editor root.
  const refocusAt = useRef<number | null>(null)
  const removeRow = (section: DraftSection, index: number, key: string) => {
    const rows = rootRef.current ? [...rootRef.current.querySelectorAll('[data-row-key]')] : []
    refocusAt.current = rows.findIndex(el => el.getAttribute('data-row-key') === key)
    dispatch({ type: 'remove', section, index })
  }
  useLayoutEffect(() => {
    const at = refocusAt.current
    const root = rootRef.current
    refocusAt.current = null
    if (at === null || !root || root.contains(document.activeElement)) return
    const rows = [...root.querySelectorAll<HTMLElement>('[data-row-key]')]
    ;(rows[Math.min(Math.max(at, 0), rows.length - 1)] ?? root).focus()
  }, [draft])
  const keys = useRef<EditorKeyHandlers>({ undo() {}, redo() {}, save() {}, closeCard() {} })
  // Piece B: the rows' detail card with its ↑ / ↓ and Esc, the row menu and the double-click (`DetailFlyout`).
  const card = useDetailCard({ rootRef, noCard, keysRef: keys, select: setSelected, cardSlot })
  keys.current = {
    // A read-only editor never edits, so it has nothing to undo or redo.
    undo: () => setDraft(d => (d ? undo(d) : d)),
    redo: () => setDraft(d => (d ? redo(d) : d)),
    save: doSave,
    closeCard: card.closeCard,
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

  // Piece C: the add routes — the "+" popover, ⇐ and [Relink] (`AddItemsPopover`).
  const adding = usePresetAdding({
    rootRef,
    presetPath: draft?.path ?? path,
    lists: draft ? currentLists(draft) : null,
    selected,
    readOnly,
    dispatch,
  })
  const rowView: RowView = {
    readOnly,
    marks,
    expanded,
    toggle,
    selectedKey: selected?.key ?? null,
    // Piece B: a press also opens, swaps or closes the row's card.
    select: row => {
      setSelected(row)
      card.pressed(row)
    },
    gestures: card.gestures,
    relink: adding.relink,
    focusKey,
    flashKey,
    onFocused,
    dispatch,
    removeRow,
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
              disabled={!dirty || draft.generation === null || saveState.saving}
              style={dirty ? { color: 'var(--accent)', border: '1px solid var(--accent)' } : { border: '1px solid var(--border)' }}
              onClick={doSave}
            >
              {t('presetEditor.save')}
            </button>
          </div>
        ) : null}
      </div>
      {saveState.saving ? (
        <p role="status" className="shrink-0 text-muted">
          {t('presetEditor.saving')}
        </p>
      ) : null}
      {saveState.failure !== null ? (
        <p role="alert" className="flex shrink-0 items-center gap-1" style={{ color: 'var(--cue-warning)' }}>
          <span className="min-w-0">{t('presetEditor.saveFailed', { why: saveState.failure })}</span>
          <button
            type="button"
            className="shrink-0 rounded px-0.5 hover:bg-[var(--row-hover-bg)]"
            aria-label={t('presetEditor.dismissFailure')}
            title={t('presetEditor.dismissFailure')}
            onClick={dismissSaveFailure}
          >
            <X size={12} aria-hidden="true" />
          </button>
        </p>
      ) : null}
      {dirty && draft.generation === null && pairError === null ? (
        <p role="status" className="shrink-0 text-muted">
          {t('presetEditor.waitingForLibrary')}
        </p>
      ) : null}
      {(get.error ?? pairError) ? (
        <p role="alert" className="shrink-0" style={{ color: 'var(--cue-warning)' }}>
          {t('presetEditor.readFailed', { why: failureText(get.error ?? pairError) })}
        </p>
      ) : null}
      {dirty && check.error ? (
        <p role="alert" className="shrink-0" style={{ color: 'var(--cue-warning)' }}>
          {t('presetEditor.checkFailed', { why: failureText(check.error) })}
        </p>
      ) : null}
      <ProblemList rows={problems} canPress={row => targetsOf(row, path).length > 0} onPress={pressProblem} />
      {/* Piece C: the result line of the last ⇐ or relink, and the open add / relink popover. */}
      {adding.layer}
      {lists ? (
        <RowViewContext.Provider value={rowView}>
          {/* Piece D: the drag scope of the ⋮⋮ handles and Alt+↑ / Alt+↓ (draws no box of its own). */}
          <ReorderScope lists={lists} dispatch={dispatch}>
          <div className="min-h-0 flex-1 overflow-auto">
            {DRAFT_SECTIONS.map(section => {
              const rows = lists[section].map((entry, index) => ({ entry, index }))
              // D2: skills are listed by name; the others in file order.
              if (section === 'skills') rows.sort((a, b) => lastPart(a.entry.path).localeCompare(lastPart(b.entry.path)))
              // Piece E: the folder section — its "+" adds a typed or picked folder through the preset.previewFolder guard.
              if (section === 'folders') {
                return (
                  <FolderSection
                    key={section}
                    title={t(SECTION_TITLES.folders)}
                    conflicts={conflictLines.folders}
                    folders={lists.folders}
                    readOnly={readOnly}
                    after={selected?.section === 'folders' && selected.index !== null ? selected.path : null}
                    dispatch={dispatch}
                  >
                    {rows.map(({ entry, index }) => (
                      <ListRow key={`${section}:${index}`} section={section} entry={entry} chain={[]} depth={0} index={index} />
                    ))}
                  </FolderSection>
                )
              }
              return (
                <EditorSection
                  key={section}
                  section={section}
                  title={t(SECTION_TITLES[section])}
                  conflicts={conflictLines[section]}
                  // Piece C: "+" (search this kind) and "⇐" (add the selection of another library slot).
                  {...adding.sectionProps(section)}
                >
                  {rows.map(({ entry, index }) => (
                    <ListRow
                      key={`${section}:${index}`}
                      section={section}
                      entry={entry}
                      chain={[]}
                      depth={0}
                      index={index}
                      state={states.get(`${section}:${keyOf(section, [], entry.path)}`)}
                    />
                  ))}
                </EditorSection>
              )
            })}
          </div>
          </ReorderScope>
        </RowViewContext.Provider>
      ) : null}
      {card.layer}
      {confirm.dialog}
    </div>
  )
}
