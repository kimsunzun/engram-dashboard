// The preset editor (PRD R21 · R59 / B15 — one shared component: the library right pane, the agent preset slot and the block
//   window). Its target is a preset or an agent (`EditorTarget`); an agent target is `AgentTargetEditor`, everything below is the
//   preset target. Top to bottom: the head (name · ● · "Used by N agents" · Graph · [↶] [↷] [Save]), the problem list, then the
//   six sections (presets · instructions · skills · hooks · settings · folders) drawn from the draft. Graph shows the preset in the
//   reference graph (`referenceGraph.show {item}` — the LLM's command); its failure stays on the editor's line until the next edit, undo / redo or Graph press (Save does not clear it).
// Edits change only the in-memory draft (`presetDraft`); [Save] writes it with one `preset.save` (`useSavePreset`). An unsaved
//   draft is judged by a debounced `preset.check` — the problem list, the row marks and the conflict lines follow it; a clean
//   draft shows what `preset.get` said about the file. The draft goes when the editor unmounts (hold 23: no draft file, no prompt).
// `readOnly` (a built-in preset): no edits, no buttons and no `preset.check` (the daemon refuses a check of the built-in mount).
// An expanded preset row lists what that preset holds, read-only and flat, its own preset rows expandable in turn (SD34 — `EditorRows`).
// The root carries `data-focus-scope="preset-editor"`: the presetEditor.* key commands act on the editor holding the focus.

import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState, type ReactNode, type RefObject } from 'react'
import { Network, Redo2, Undo2, X } from 'lucide-react'

import { agentClient } from '../../api/clientFactory'
import type { PresetCheckArgs, ProblemRow } from '../../api/busTypes'
import { FOCUS_SCOPE_ATTR, PRESET_EDITOR_SCOPE } from '../../commands/focusScope'
import { graphFailureText, showInReferenceGraph } from '../../commands/referenceGraphCommands'
import { t } from '../../i18n'
import { blockReasonText, escapeControls } from '../../lib/launchText'
import { lastPart } from '../../lib/libraryPath'
import { reasonCode } from '../../lib/refusalCode'
import { failureWhy } from '../../slots/library/detail/detailWords'
import { putPresetView, useLibraryStatus, usePresetCheck, usePresetGet } from '../../slots/library/libraryQueries'
import { useConfirm } from '../ui/ConfirmDialog'
import AgentTargetEditor, { type AgentTargetEdits } from './AgentTargetEditor'
import { useDetailCard } from './DetailFlyout'
import EditorSection from './EditorSection'
import { keyOf, ListRow, presetName, RowViewContext, statesOf, useRowFocus, type RowView } from './EditorRows'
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
  undo,
  type DraftEdit,
  type DraftLists,
  type DraftSection,
  type PresetDraft,
  type RootGeneration,
} from './presetDraft'
import { attachEditorKeys, registerPresetEditorCommands, type EditorKeyHandlers } from './presetEditorCommands'
import { folderItem, marksByRow, splitKey, targetsOf, unmodeledRows } from './presetProblems'
import { failureText, listTitle, SECTION_TITLES } from './presetWords'
import ProblemList from './ProblemList'
import { useSavePreset, type SaveRequest } from './useSavePreset'
// Piece C: the add routes — the "+" popover, ⇐ and [Relink].
import { usePresetAdding } from './AddItemsPopover'
// Piece D: ⋮⋮ order.
import { ReorderScope } from './ReorderHandle'

/** How long the draft rests before `preset.check` judges it. */
export const PRESET_CHECK_DELAY_MS = 300
export { ROW_FLASH_MS } from './EditorRows'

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

/**
 * What the editor shows (CP1 · PRD R59 ④).
 * - `preset` — a library path or `built-in/default`: an edit draft with ↶ ↷ and [Save] (`preset.save`).
 * - `agent` — an agent id: its working folder and its presets (`agent.presets` · `agent.launchBlocks`). No draft, no undo / redo
 *   and no [Save] (SD26): each edit applies at once through its `agent.*` bus command (`AgentTargetEdits`).
 * A host keys the editor by its target (`key={path}` / `key={agentId}`): a preset's draft belongs to the preset it was started for,
 * and another target must start a fresh editor.
 */
export type EditorTarget = { kind: 'preset'; path: string } | { kind: 'agent'; agentId: string }

export interface PresetEditorProps {
  target: EditorTarget
  /** A preset target shown without edits, buttons or `preset.check` (a built-in). */
  readOnly?: boolean
  /** The block window (step 13 ④): a row press only selects, no card opens. */
  noCard?: boolean
  /** Draws the open detail card instead of `DetailFlyout`; called only when `noCard` is off and a row's card is open. */
  cardSlot?: (selected: SelectedRow) => ReactNode
  /**
   * An agent target's host — its slot, or the block window's page: the detail card attaches outside its right edge from its top at
   * its full height, and a press on its empty space clears the selected row (PRD L186); a press outside it keeps the row (PRD L203).
   * Absent = the editor's own root. Ignored for a preset target (the library: the card at the editor's left edge).
   */
  hostRef?: RefObject<HTMLElement | null>
  /** Which edits of an agent target's Presets area are on; absent or off = that control is not drawn. Ignored for a preset target. */
  agentEdits?: AgentTargetEdits
}

/** The editor: a preset target or an agent target, each with its own state. */
export default function PresetEditor({ target, readOnly, agentEdits, hostRef, ...shared }: PresetEditorProps) {
  return target.kind === 'agent' ? (
    <AgentTargetEditor agentId={target.agentId} agentEdits={agentEdits} hostRef={hostRef} {...shared} />
  ) : (
    <PresetTargetEditor path={target.path} readOnly={readOnly} {...shared} />
  )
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

function PresetTargetEditor({
  path,
  readOnly = false,
  noCard = false,
  cardSlot,
}: Omit<PresetEditorProps, 'target' | 'agentEdits' | 'hostRef'> & { path: string }) {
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

  // The add routes' result line and the Graph failure go at the next edit (`usePresetAdding`, below).
  const [note, setNote] = useState<string | null>(null)
  const dismissResult = useRef<() => void>(() => {})
  const editing = useCallback(() => {
    dismissResult.current()
    setNote(null)
  }, [])
  // The draft's one edit entrance — rows, sections and the pieces' parts.
  const dispatch = useCallback(
    (edit: DraftEdit) => {
      editing()
      setDraft(d => (d ? applyEdit(d, edit) : d))
    },
    [editing],
  )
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

  const [chosen, setSelected] = useState<SelectedRow | null>(null)
  // The selection stays valid across remove, undo and a reload: re-indexed by its key, dropped while its row is gone.
  const selected = useMemo(() => validSelection(chosen, draft ? currentLists(draft) : null), [chosen, draft])
  const { expanded, toggle, focusKey, flashKey, onFocused, goTo, renameKeys } = useRowFocus()
  const pressProblem = (row: ProblemRow) => goTo(targetsOf(row, path)[0])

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
    undo: () => {
      editing()
      setDraft(d => (d ? undo(d) : d))
    },
    redo: () => {
      editing()
      setDraft(d => (d ? redo(d) : d))
    },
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
    onRelinked: renameKeys,
    dispatch,
  })
  dismissResult.current = adding.dismissResult
  const name = presetName(path)
  const showGraph = () => {
    setNote(null)
    showInReferenceGraph({ item: path }).catch((e: unknown) =>
      setNote(graphFailureText({ item: path }, name, e, error => escapeControls(failureWhy(error)))),
    )
  }
  const rowView: RowView = {
    readOnly,
    orderable: !readOnly,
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
    // The editor's own rows always carry their index.
    removeRow: readOnly ? null : (section, index, key) => {
      if (index !== null) removeRow(section, index, key)
    },
  }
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
      {/* The row wraps: in a narrow pane the buttons go to a line of their own rather than cutting the name to "q…"; a name too
          long for the whole width still truncates on its line. */}
      <div className="flex shrink-0 flex-wrap items-center gap-1">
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
        <div className="ml-auto flex shrink-0 items-center gap-0.5">
          {/* ADR-0503 d10: Graph at the head's right end, before undo (PRD OD6). */}
          <button
            type="button"
            className={`flex items-center gap-0.5 ${HEAD_BUTTON}`}
            title={t('graphLinks.showInGraph')}
            onClick={showGraph}
          >
            <Network size={14} aria-hidden="true" />
            {t('graphLinks.graph')}
          </button>
          {!readOnly ? (
            <>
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
            </>
          ) : null}
        </div>
      </div>
      {note !== null ? (
        <p role="alert" className="shrink-0" style={{ color: 'var(--cue-warning)' }}>
          {note}
        </p>
      ) : null}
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
