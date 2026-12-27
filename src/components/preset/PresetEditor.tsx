// The preset editor (PRD R21 · R59 / B15 — one shared component: the library right pane, the agent preset slot and the block
//   window). Its target is a preset or an agent (`EditorTarget`); an agent target is `AgentTargetEditor`, everything below is the
//   preset target. Top to bottom: the head (the lock in a library slot · name · ● · "Used by N agents" · Graph · [↶] [↷] [Revert]
//   [Save]), the problem list, then the six sections (presets · instructions · skills · hooks · settings · folders) drawn from the draft.
//   The lock (ADR-0524) is the library slot's: locked, the slot keeps this editor while its list selection changes; a locked preset that
//   reads NOT_FOUND (deleted or moved) sends the guarded unlock. Graph shows the preset in the
//   reference graph (`referenceGraph.show {item}` — the LLM's command); its failure stays on the editor's line until the next edit, undo / redo or Graph press (Save does not clear it).
// The preset target edits the shell's one draft of that preset, shared by every view of it in every window (ADR-0522 · ADR-0525 —
//   `PresetDraftBinding`): an edit, undo or redo is sent to the shell, edits made in another view show here at once, and [Save] ·
//   Ctrl+S · [Revert] ask the shell, which saves (`preset.save` with only the lists that changed) or puts the baseline back. The undo
//   history is this view's own and spans saves (ui-rules R6). The draft outlives the editor: closing a tab, slot or pop-out with it
//   asks first (`draftClose.ts`), switching to another preset does not (ADR-0525 decision 4). An unsaved draft is judged by a
//   debounced `preset.check` — the problem list, the row marks and the conflict lines follow it; a clean draft shows what
//   `preset.get` said about the file.
// `readOnly` (a preset in a mount whose `library.status` row is not `writable`): no draft, no edits, no buttons and no `preset.check`.
// An expanded preset row lists what that preset holds, read-only and flat, its own preset rows expandable in turn (SD34 — `EditorRows`).
// The root carries `data-focus-scope="preset-editor"`: the presetEditor.* key commands act on the editor holding the focus.

import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState, useSyncExternalStore, type ReactNode, type RefObject } from 'react'
import { Lock, LockOpen, Network, Redo2, Undo2, X } from 'lucide-react'

import { BusCommandError } from '../../api/agentClient'
import type { PresetCheckArgs, ProblemRow } from '../../api/busTypes'
import type { KeybindingsClient } from '../../api/keybindingsClient'
import { FOCUS_SCOPE_ATTR, PRESET_EDITOR_SCOPE } from '../../commands/focusScope'
import { graphFailureText, showInReferenceGraph } from '../../commands/referenceGraphCommands'
import { t } from '../../i18n'
import { useKeyLabels, usePlaceChain, withKey } from '../../keymap/labels'
import { blockReasonText, escapeControls } from '../../lib/launchText'
import { lastPart } from '../../lib/libraryPath'
import { failureWhy } from '../../slots/library/detail/detailWords'
import { onPresetRead, rereadPreset, useLibraryStatus, usePresetCheck, usePresetGet } from '../../slots/library/libraryQueries'
import AgentTargetEditor, { type AgentTargetEdits } from './AgentTargetEditor'
import { PRESET_CHECK_DELAY_MS, useDebounced } from './checkDelay'
import { useDetailCard } from './DetailFlyout'
import EditorSection from './EditorSection'
import { keyOf, ListRow, presetName, RowViewContext, statesOf, useRowFocus, type RowView } from './EditorRows'
import FolderSection from './FolderSection'
import {
  canRedo,
  canUndo,
  checkArgs as draftCheckArgs,
  DRAFT_SECTIONS,
  isDirty,
  listsOf,
  shownLists,
  type DraftEdit,
  type DraftLists,
  type DraftSection,
} from './presetDraft'
import { PresetDraftBinding } from './presetDraftBinding'
import { attachEditorKeys, PRESET_EDITOR_COMMANDS, registerPresetEditorCommands, type EditorKeyHandlers } from './presetEditorCommands'
import { folderItem, marksByRow, splitKey, targetsOf } from './presetProblems'
import { failureText, SECTION_TITLES } from './presetWords'
import ProblemList from './ProblemList'
// Piece C: the add routes — the "+" popover, ⇐ and [Relink].
import { usePresetAdding } from './AddItemsPopover'
// Piece D: ⋮⋮ order.
import { ReorderScope } from './ReorderHandle'

export { PRESET_CHECK_DELAY_MS } from './checkDelay'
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
 * - `preset` — a library path or `built-in/presets/default.yaml`: the shell's draft of it with ↶ ↷, [Revert] and [Save].
 * - `agent` — an agent id: its working folder and its presets (`agent.presets` · `agent.launchBlocks`). No draft, no undo / redo
 *   and no [Save] (SD26): each edit applies at once through its `agent.*` bus command (`AgentTargetEdits`).
 * A host keys the editor by its target (`key={path}` / `key={agentId}`): its undo history belongs to the preset it was started for,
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
  /** A library slot's lock (ADR-0524); absent = no lock (the agent preset slot, the block window). Ignored for an agent target. */
  lock?: EditorLock
  /** The keybindings whose keys the head's tooltips show — a test plugs in a fake here (ADR-0012). Ignored for an agent target. */
  keybindings?: KeybindingsClient
}

/** The library slot's editor lock — kept in the shell's view state of that number (`libraryView.setLock`). */
export interface EditorLock {
  /** The editor keeps this preset while the list selection changes. */
  locked: boolean
  /** Locks (the preset shown) or unlocks; rejects with the shell's refusal. */
  toggle: () => Promise<void>
  /**
   * The guarded unlock — only while the lock still names `path` — sent on each `preset.get` of `path` answering NOT_FOUND; rejects
   * with the shell's refusal or the invoke's failure.
   */
  release: (path: string) => Promise<void>
}

/** The editor: a preset target or an agent target, each with its own state. */
export default function PresetEditor({ target, readOnly, agentEdits, hostRef, lock, keybindings, ...shared }: PresetEditorProps) {
  return target.kind === 'agent' ? (
    <AgentTargetEditor agentId={target.agentId} agentEdits={agentEdits} hostRef={hostRef} {...shared} />
  ) : (
    <PresetTargetEditor path={target.path} readOnly={readOnly} lock={lock} keybindings={keybindings} {...shared} />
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

/**
 * The binding of this editor to the shell's draft of `path` — one per mount (Strict Mode's second run makes its own); `null` = none
 * (read-only, or no daemon known yet). ADR-0525: each `preset.get` of `path` under its daemon goes to the binding with its own answer
 * and the `rev` the binding held when it started (`beginRead` — only a read started after the open, never a cached answer); the
 * watch starts with the binding, so the read its open asks for is heard.
 */
function useDraftBinding(daemonId: string | null, path: string, rootRef: RefObject<HTMLElement | null>): PresetDraftBinding | null {
  const [binding, setBinding] = useState<PresetDraftBinding | null>(null)
  useEffect(() => {
    if (daemonId === null) return
    const bound = new PresetDraftBinding(daemonId, path, { reread: () => void rereadPreset(path), element: () => rootRef.current })
    const unwatch = onPresetRead((read, readDaemon) => (read === path && readDaemon === daemonId ? bound.beginRead() : null))
    bound.start()
    setBinding(bound)
    return () => {
      unwatch()
      bound.stop()
      setBinding(current => (current === bound ? null : current))
    }
  }, [daemonId, path, rootRef])
  return binding
}

const NO_BINDING = () => () => {}

function PresetTargetEditor({
  path,
  readOnly = false,
  noCard = false,
  cardSlot,
  lock,
  keybindings,
}: Omit<PresetEditorProps, 'target' | 'agentEdits' | 'hostRef'> & { path: string }) {
  const rootRef = useRef<HTMLDivElement>(null)
  const get = usePresetGet(path)
  const daemonId = useLibraryStatus().data?.daemon_id ?? null
  // ADR-0525: the draft is the shell's, one per (daemon, preset) — a read-only preset has none.
  const binding = useDraftBinding(readOnly ? null : daemonId, path, rootRef)
  const bound = useSyncExternalStore(binding?.subscribe ?? NO_BINDING, () => binding?.getState() ?? null)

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
      binding?.edit(edit)
    },
    [editing, binding],
  )

  const view = bound?.view ?? null
  const lists = readOnly ? (get.data ? listsOf(get.data) : null) : view && shownLists(view)
  const dirty = view !== null && isDirty(view)
  const saving = bound !== null && (bound.saveOut || bound.view.saving)
  const checkArgs = useMemo<PresetCheckArgs | null>(() => (view !== null && isDirty(view) ? draftCheckArgs(view) : null), [view])
  const settledArgs = useDebounced(checkArgs, PRESET_CHECK_DELAY_MS)
  const check = usePresetCheck(settledArgs)
  // A check counts only for a settled unsaved draft — the cache would otherwise show the last check of an earlier draft.
  const source = settledArgs !== null ? (check.data ?? get.data) : get.data
  const states = useMemo(() => statesOf(get.data), [get.data])
  const problems = useMemo(() => (source ? [...source.conflicts, ...source.problems] : []), [source])
  const marks = useMemo(() => marksByRow(problems, path), [problems, path])

  const [chosen, setSelected] = useState<SelectedRow | null>(null)
  // The selection stays valid across remove, undo and a reload: re-indexed by its key, dropped while its row is gone.
  const selected = useMemo(() => validSelection(chosen, lists), [chosen, lists])
  const { expanded, toggle, focusKey, flashKey, onFocused, goTo, renameKeys } = useRowFocus()
  const pressProblem = (row: ProblemRow) => goTo(targetsOf(row, path)[0])

  // [Save] and Ctrl+S — the shell saves (ADR-0525); off while a save of this draft is out.
  const doSave = () => {
    if (binding !== null && dirty && !saving) void binding.save()
  }
  // [Revert] — no confirm (ui-rules R7): the shell puts the baseline back and the preset is read again.
  const doRevert = () => {
    if (binding === null || !dirty) return
    editing()
    void binding.revert()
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
  }, [view])
  const keys = useRef<EditorKeyHandlers>({ undo() {}, redo() {}, save() {}, closeCard() {} })
  // Piece B: the rows' detail card with its ↑ / ↓ and Esc, the row menu and the double-click (`DetailFlyout`).
  const card = useDetailCard({ rootRef, noCard, keysRef: keys, select: setSelected, cardSlot })
  keys.current = {
    // A read-only editor never edits, so it has nothing to undo or redo.
    undo: () => {
      editing()
      binding?.undo()
    },
    redo: () => {
      editing()
      binding?.redo()
    },
    save: doSave,
    closeCard: card.closeCard,
  }
  // Before the place chain below is read: a key label exists only for a registered command.
  useLayoutEffect(() => registerPresetEditorCommands(), [])
  // ADR-0535
  const labels = useKeyLabels(keybindings)
  const chain = usePlaceChain(rootRef)
  const undoTitle = withKey(t('presetEditor.undo'), labels(PRESET_EDITOR_COMMANDS.undo, chain))
  const redoTitle = withKey(t('presetEditor.redo'), labels(PRESET_EDITOR_COMMANDS.redo, chain))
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
    presetPath: view?.path ?? path,
    lists,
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
  // ADR-0524 d3: a locked preset deleted or moved away (by anyone) releases the lock — guarded by the path read, so an answer about
  //   it never clears a newer lock on another preset. Every NOT_FOUND read sends it, so a release that failed goes again on the next
  //   read. Its failure shows on a line of its own (failure-reporting rule a) only while it is the latest attempt for this lock and
  //   read: a newer attempt, the lock changing or the preset reading again takes it away, and an older attempt's late answer is ignored.
  const goneRead = get.error instanceof BusCommandError && get.error.code === 'NOT_FOUND' ? get.errorUpdateCount : null
  const locked = lock?.locked === true
  const release = useRef(lock?.release)
  release.current = lock?.release
  const [releaseFailure, setReleaseFailure] = useState<string | null>(null)
  const releaseAttempt = useRef(0)
  useEffect(() => {
    const attempt = ++releaseAttempt.current
    setReleaseFailure(null)
    if (locked && goneRead !== null && release.current) {
      release.current(path).catch((e: unknown) => {
        console.error(`[PresetEditor] libraryView.setLock release of ${escapeControls(path)} failed: ${escapeControls(failureText(e))}`)
        if (attempt === releaseAttempt.current) setReleaseFailure(failureText(e))
      })
    }
  }, [locked, goneRead, path])
  const toggleLock = () => {
    if (!lock) return
    setNote(null)
    lock.toggle().catch((e: unknown) => setNote(t('presetEditor.lockFailed', { why: failureText(e) })))
  }

  return (
    <div
      ref={rootRef}
      // ADR-0526: the keymap's `presetEditor` area marker (`src/keymap/areas.ts`), and the slot menu's key-label place (`SlotContextMenu.tsx`).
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
        {/* ADR-0524 d2 · ui-rules R12: the lock before the name, apart from the document commands on the right. */}
        {lock ? (
          <button
            type="button"
            className={HEAD_BUTTON}
            aria-pressed={lock.locked}
            aria-label={t('presetEditor.lock')}
            title={t('presetEditor.lock')}
            onClick={toggleLock}
          >
            {lock.locked ? <Lock size={14} aria-hidden="true" /> : <LockOpen size={14} aria-hidden="true" />}
          </button>
        ) : null}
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
                aria-label={undoTitle}
                title={undoTitle}
                disabled={view === null || !canUndo(view)}
                onClick={() => keys.current.undo()}
              >
                <Undo2 size={14} aria-hidden="true" />
              </button>
              <button
                type="button"
                className={HEAD_BUTTON}
                aria-label={redoTitle}
                title={redoTitle}
                disabled={view === null || !canRedo(view)}
                onClick={() => keys.current.redo()}
              >
                <Redo2 size={14} aria-hidden="true" />
              </button>
              {/* ui-rules R7: [Revert] in the right group before [Save], no confirm. */}
              <button
                type="button"
                className={HEAD_BUTTON}
                title={t('presetDrafts.revertTooltip')}
                disabled={!dirty || saving}
                style={{ border: '1px solid var(--border)' }}
                onClick={doRevert}
              >
                {t('presetDrafts.revert')}
              </button>
              <button
                type="button"
                className={HEAD_BUTTON}
                title={withKey(t('presetEditor.save'), labels(PRESET_EDITOR_COMMANDS.save, chain))}
                disabled={!dirty || saving}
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
      {releaseFailure !== null ? (
        <p role="alert" className="shrink-0" style={{ color: 'var(--cue-warning)' }}>
          {t('presetEditor.unlockFailed', { why: releaseFailure })}
        </p>
      ) : null}
      {saving ? (
        <p role="status" className="shrink-0 text-muted">
          {t('presetEditor.saving')}
        </p>
      ) : null}
      {bound?.saveFailure != null ? (
        <p role="alert" className="flex shrink-0 items-center gap-1" style={{ color: 'var(--cue-warning)' }}>
          <span className="min-w-0">{t('presetEditor.saveFailed', { why: bound.saveFailure })}</span>
          <button
            type="button"
            className="shrink-0 rounded px-0.5 hover:bg-[var(--row-hover-bg)]"
            aria-label={t('presetEditor.dismissFailure')}
            title={t('presetEditor.dismissFailure')}
            onClick={() => binding?.dismissSaveFailure()}
          >
            <X size={12} aria-hidden="true" />
          </button>
        </p>
      ) : null}
      {dirty && bound?.hint ? (
        // M96: the file changed outside Engram under this unsaved draft.
        <p role="status" className="shrink-0" style={{ color: 'var(--cue-warning)' }}>
          {t('presetDrafts.changedMeanwhile')}
        </p>
      ) : null}
      {bound?.failure != null ? (
        <p role="alert" className="shrink-0" style={{ color: 'var(--cue-warning)' }}>
          {t('presetDrafts.draftFailed', { why: bound.failure })}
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
    </div>
  )
}