// The preset editor's agent target (PRD R31 · R32 · SD24–26 · SD36 · SD37): an agent's two areas — "Working folder"
//   (`WorkspaceField`) and "Presets" (`built-in/presets/default.yaml` as the plain first row when the Default slot is on, then the attached
//   presets in attach order, each expanding read-only as in the preset target, folder entries included) — under a head (name ·
//   backend · mode · Graph) and the problem list. Its reads are `useAgentPresets`; the host mounts the re-fetch causes.
// No draft, no undo / redo and no Save, and no "applies at next launch" line (SD25 · SD26): each edit goes out at once through its
//   bus command (`useAgentPresetEdits`) — the host turns them on (`AgentTargetEdits`); one left off draws no control.
// The problem list = `agent.presets` `conflicts` + `problems`, the agent-level rows of `agent.launchBlocks` (working folder ·
//   command line — the launch check alone runs them) and the codex terminal omission notices as ⚠ lines (SD19, with ⚠ on the rows
//   they name and on a folded preset row holding one). Rows not loaded for this agent are dimmed with the reason in a tooltip, no
//   mark (SD24): rows tagged for another backend, and settings rows with fields for other backends only (ADR-0503 d5).
// The two areas fold through one set shared by every agent preset slot (`agentPresets.setCollapse` — the LLM's command; the head
//   follows the shell's `agent-presets:collapse` notice); a folded area's content stays mounted, hidden. A detail card attaches
//   outside the host slot's right edge (PRD L186) and a double-click goes through the shell's find-and-focus (`DetailFlyout` `agent`).

import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState, type ReactNode, type RefObject } from 'react'
import { ChevronDown, ChevronRight, Network } from 'lucide-react'

import type { AgentPresetsOk, ProblemRow } from '../../api/busTypes'
import { FOCUS_SCOPE_ATTR, PRESET_EDITOR_SCOPE } from '../../commands/focusScope'
import { graphFailureText, showInReferenceGraph } from '../../commands/referenceGraphCommands'
import { t } from '../../i18n'
import { blockReasonText, escapeControls, launchNoticeText } from '../../lib/launchText'
import {
  CollapseNotRedrawnError,
  installAgentPresetsCollapse,
  refreshAgentPresetsCollapse,
  setAgentPresetsCollapse,
  useAgentPresetsCollapse,
  type PresetsArea,
} from '../../slots/agent-presets/agentPresetsCollapse'
import { useAgentPresets } from '../../slots/agent-presets/useAgentPresets'
import { failureWhy } from '../../slots/library/detail/detailWords'
import { usePresetGets } from '../../slots/library/libraryQueries'
import { Button } from '../ui/Button'
import { SoftDisabledButton } from '../ui/SoftDisabledButton'
import {
  AGENT_ROOT,
  agentLevelRows,
  BUILT_IN_DEFAULT,
  exclusionReason,
  folderStatusMarks,
  isAgentLevelRow,
  isWorkingFolderRow,
  omissionKeys,
  omissionNotices,
  omissionOf,
} from './agentTarget'
import { MODE_WORDS, useDetailCard } from './DetailFlyout'
import { ListRow, RowViewContext, useRowFocus, type RowNote, type RowView } from './EditorRows'
import { EDITOR_TITLE, SECTION_HEAD, SECTION_TITLE, SectionButtons } from './EditorSection'
import { listsOf, type DraftEntry, type DraftLists, type DraftSection } from './presetDraft'
import { attachEditorKeys, registerPresetEditorCommands, type EditorKeyHandlers } from './presetEditorCommands'
import type { PresetEditorProps, SelectedRow } from './PresetEditor'
import { isInside, marksByRow, targetsOf } from './presetProblems'
import { failureText } from './presetWords'
import ProblemList from './ProblemList'
import { ReorderScope } from './ReorderHandle'
import type { MoveSink } from './useSectionReorder'
import { useAgentPresetEdits } from './useAgentPresetEdits'
import WorkspaceField from './WorkspaceField'

/**
 * The edits of the Presets area a host turns on (PRD R31) — each one bus command that applies at once (`useAgentPresetEdits`). One
 * left off draws no control.
 */
export interface AgentTargetEdits {
  /** "+" and "⇐" on the Presets area head — `agent.attachPreset`. */
  attach?: boolean
  /** × on a row of the Presets area, `built-in/presets/default.yaml` included (asked first) — `agent.detachPreset`. */
  detach?: boolean
  /** ⋮⋮ · Alt+↑ / Alt+↓ on an attached preset — `agent.reorderPresets`. */
  reorder?: boolean
  /** [Relink] on a not-found attached preset — `library.relink`. */
  relink?: boolean
}

export type AgentTargetEditorProps = Pick<PresetEditorProps, 'noCard' | 'cardSlot' | 'hostRef' | 'agentEdits'> & {
  agentId: string
}

const NO_LISTS: Omit<DraftLists, 'presets'> = { instructions: [], skills: [], hooks: [], settings: [], folders: [] }
const NO_ROWS: DraftLists = { presets: [], ...NO_LISTS }
const NO_PATHS: readonly string[] = []

/**
 * The rows the codex terminal omission notices name, by row key (`omissionKeys`): the presets the Presets area reaches are read
 * (`preset.get`, the expanded rows' cache) only while such a notice is there. They are re-read with that cache — a library change
 * re-reads a nested preset even when the `agent.presets` answer stays the same — and the marks keep the last reads meanwhile.
 */
function useOmissionKeys(view: AgentPresetsOk | undefined, top: readonly string[]): ReadonlyMap<string, string> {
  const notices = useMemo(() => omissionNotices(view?.notices ?? []), [view])
  const active = view !== undefined && notices.length > 0
  // The presets the last walk reached, and the area's own from the start — each walk that reaches further reads the new ones, then
  //   walks again.
  const [reached, setReached] = useState<readonly string[]>([])
  const toRead = useMemo(() => (active ? [...new Set([...top, ...reached])] : NO_PATHS), [active, top, reached])
  const reads = usePresetGets(toRead)
  const walked = useMemo(
    () =>
      !active
        ? { keys: new Map<string, string>(), reached: [] }
        : omissionKeys(
            top,
            path => {
              const read = reads.get(path)
              // A preset that could not be read stops the walk there; the row itself says so when expanded.
              return read?.data ? listsOf(read.data) : read?.error ? NO_ROWS : undefined
            },
            omissionOf(notices),
            view.harness,
          ),
    [active, view, notices, top, reads],
  )
  const reachedNow = walked.reached.join('\n')
  useEffect(() => {
    setReached(prev => (prev.join('\n') === reachedNow ? prev : reachedNow === '' ? [] : reachedNow.split('\n')))
  }, [reachedNow])
  const failed = [...reads].filter(([, read]) => read.error !== null && read.data === undefined)
  const failedNow = failed.map(([path, read]) => `${escapeControls(path)}: ${escapeControls(String(read.error))}`).join('; ')
  useEffect(() => {
    if (failedNow !== '') console.error(`[AgentTargetEditor] preset.get failed: ${failedNow}`)
  }, [failedNow])
  return walked.keys
}

export default function AgentTargetEditor({
  agentId,
  noCard = false,
  cardSlot,
  hostRef,
  agentEdits = {},
}: AgentTargetEditorProps) {
  const rootRef = useRef<HTMLDivElement>(null)
  const { view: read, blocks, rootGeneration } = useAgentPresets(agentId)
  const [note, setNote] = useState<string | null>(null)
  const [selected, setSelected] = useState<SelectedRow | null>(null)
  const { expanded, toggle, focusKey, flashKey, onFocused, goTo, renameKeys } = useRowFocus()
  const presetEdits = useAgentPresetEdits({
    agentId,
    rootRef,
    read: read.data,
    rootGeneration,
    edits: agentEdits,
    selected,
    say: setNote,
    onRelinked: renameKeys,
  })
  const view = presetEdits.view
  const collapse = useAgentPresetsCollapse()

  // Every mount re-reads: the fold notice reaches only windows showing an agent preset slot and the open block windows, so this one
  //   may be behind.
  useEffect(() => {
    installAgentPresetsCollapse()
      .then(listening => (listening ? refreshAgentPresetsCollapse() : undefined))
      .catch((e: unknown) => console.error(`[AgentTargetEditor] view_states failed: ${escapeControls(String(e))}`))
  }, [])

  const problems = useMemo(() => (view ? [...view.conflicts, ...view.problems] : []), [view])
  const listed = useMemo(() => [...problems, ...agentLevelRows(blocks.data?.reasons ?? [])], [problems, blocks.data])
  const noticeLines = useMemo(() => omissionNotices(view?.notices ?? []).map(launchNoticeText), [view])
  const marks = useMemo(() => {
    const byRow = marksByRow(problems, AGENT_ROOT)
    for (const [key, rows] of folderStatusMarks(view?.folders ?? [], byRow)) byRow.set(key, rows)
    return byRow
  }, [problems, view])
  const top = useMemo(
    () => (view?.takes_presets ? [...(view.default_preset ? [BUILT_IN_DEFAULT] : []), ...view.presets] : []),
    [view],
  )
  const omitted = useOmissionKeys(view, top)
  const backend = view?.harness ?? null
  const rowNote = useCallback(
    (_section: DraftSection, entry: DraftEntry, key: string): RowNote => ({
      dimmed: backend === null ? null : exclusionReason(entry, backend),
      notice: omitted.get(key) ?? null,
    }),
    [backend, omitted],
  )
  const noticeInside = useCallback((key: string) => [...omitted.keys()].some(k => isInside(k, key)), [omitted])

  const [fieldFocus, setFieldFocus] = useState(false)
  const onFieldFocused = useCallback(() => setFieldFocus(false), [])

  // SD26: an agent target has no undo, redo or save — those keys do nothing in it.
  const keys = useRef<EditorKeyHandlers>({ undo() {}, redo() {}, save() {}, closeCard() {} })
  const card = useDetailCard({
    rootRef,
    noCard,
    keysRef: keys,
    select: setSelected,
    cardSlot,
    mode: 'agent',
    hostRef,
  })
  keys.current = { undo() {}, redo() {}, save() {}, closeCard: card.closeCard }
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

  const folded = (area: PresetsArea) =>
    collapse !== null && (area === 'WorkingFolder' ? collapse.working_folder : collapse.presets)
  // A problem line pressed while its area is folded waits here for the shell's notice that opens it; a failed write, or an open this
  //   window cannot follow (no listener and a failed read), drops it.
  const [pending, setPending] = useState<{ area: PresetsArea; key: string | null } | null>(null)
  const fold = (area: PresetsArea, collapsed: boolean) => {
    setNote(null)
    setAgentPresetsCollapse(area, collapsed).catch((e: unknown) => {
      setPending(null)
      // Written, but not drawn here: the line says the change happened, until a notice draws it.
      if (e instanceof CollapseNotRedrawnError) {
        const why = escapeControls(failureWhy(e.reason))
        const line = t(collapsed ? 'agentPresets.collapsedNotRedrawn' : 'agentPresets.openedNotRedrawn', { why })
        setNote(line)
        setUnredrawn({ area, collapsed, line })
      } else {
        setNote(t(collapsed ? 'agentPresets.collapseFailed' : 'agentPresets.openFailed', { why: escapeControls(failureWhy(e)) }))
      }
    })
  }
  const go = useCallback(
    (key: string | null) => {
      if (key === null) setFieldFocus(true)
      else goTo(key)
    },
    [goTo],
  )
  const workingFolderFolded = folded('WorkingFolder')
  const presetsFolded = folded('Presets')
  const [unredrawn, setUnredrawn] = useState<{ area: PresetsArea; collapsed: boolean; line: string } | null>(null)
  useEffect(() => {
    if (unredrawn === null || (unredrawn.area === 'WorkingFolder' ? workingFolderFolded : presetsFolded) !== unredrawn.collapsed) return
    setUnredrawn(null)
    setNote(shown => (shown === unredrawn.line ? null : shown))
  }, [unredrawn, workingFolderFolded, presetsFolded])
  useEffect(() => {
    if (pending === null || (pending.area === 'WorkingFolder' ? workingFolderFolded : presetsFolded)) return
    setPending(null)
    go(pending.key)
  }, [pending, workingFolderFolded, presetsFolded, go])
  // G5: a line about a row takes the person there — a folded area opens first; a working-folder line goes to the field.
  const canPress = (row: ProblemRow) =>
    isWorkingFolderRow(row) || (!isAgentLevelRow(row) && targetsOf(row, AGENT_ROOT).length > 0)
  const pressProblem = (row: ProblemRow) => {
    const area: PresetsArea = isWorkingFolderRow(row) ? 'WorkingFolder' : 'Presets'
    const key = area === 'WorkingFolder' ? null : targetsOf(row, AGENT_ROOT)[0]
    if (folded(area)) {
      setPending({ area, key })
      fold(area, false)
    } else {
      go(key)
    }
  }
  // A fold hides an area's content but keeps it mounted (a typed folder and a change in flight survive); the focus inside it —
  //   or in the card of a Presets row, which closes with it — goes to the area's head, not to <body>.
  const heads = { WorkingFolder: useRef<HTMLButtonElement>(null), Presets: useRef<HTMLButtonElement>(null) }
  const bodies = { WorkingFolder: useRef<HTMLDivElement>(null), Presets: useRef<HTMLDivElement>(null) }
  useLayoutEffect(() => {
    for (const area of ['WorkingFolder', 'Presets'] as const) {
      const isFolded = area === 'WorkingFolder' ? workingFolderFolded : presetsFolded
      const inside = bodies[area].current?.contains(document.activeElement) === true || (area === 'Presets' && card.holdsFocus())
      if (isFolded && inside) heads[area].current?.focus()
    }
  }, [workingFolderFolded, presetsFolded]) // eslint-disable-line react-hooks/exhaustive-deps
  const showGraph = () => {
    setNote(null)
    showInReferenceGraph({ agent: agentId }).catch((e: unknown) =>
      setNote(graphFailureText({ agent: agentId }, view?.name ?? agentId, e, error => escapeControls(failureWhy(error)))),
    )
  }

  const { detach, reorder: onReorder, relink } = presetEdits
  const attached = useMemo<DraftEntry[]>(() => (view ? view.presets.map(path => ({ path, backend: null })) : []), [view])
  // ⋮⋮ · Alt+↑ / Alt+↓ moves of the attached presets (the only orderable rows here), with the moved row as it was when the move began.
  const move = useCallback<MoveSink>((_section, from, to, rowKey, drop) => onReorder?.(from, to, rowKey, drop), [onReorder])
  // The rows are read-only: no draft edit has a source here.
  const noEdit = useCallback(() => {}, [])
  const rowView: RowView = {
    readOnly: true,
    orderable: onReorder !== null,
    marks,
    expanded,
    toggle,
    selectedKey: selected?.key ?? null,
    // A press also opens, swaps or closes the row's card.
    select: row => {
      setSelected(row)
      card.pressed(row)
    },
    gestures: card.gestures,
    relink,
    focusKey,
    flashKey,
    onFocused,
    dispatch: noEdit,
    removeRow: detach ? (_section, _index, _key, path) => detach(path) : null,
    rowNote,
    noticeInside,
  }

  const name = view?.name ?? ''
  const rows: ReactNode[] = []
  if (view?.takes_presets) {
    if (view.default_preset) {
      // PRD R32: the built-in preset by its name (the Settings picker's wording) and its one-line description.
      rows.push(
        <ListRow
          key="default"
          section="presets"
          entry={{ path: BUILT_IN_DEFAULT, backend: null }}
          chain={[]}
          depth={0}
          index={null}
          label={{ name: t('presetEditorC.pickerDefault'), description: t('agentPresets.defaultDescription') }}
        />,
      )
    }
    attached.forEach((entry, index) =>
      rows.push(<ListRow key={`preset:${index}`} section="presets" entry={entry} chain={[]} depth={0} index={index} />),
    )
  }
  const presetRows = (
    <div role="list" aria-label={t('agentPresets.areaPresets')}>
      {rows}
    </div>
  )

  return (
    <div
      ref={rootRef}
      // ADR-0526: the keymap's `presetEditor` area marker (`src/keymap/areas.ts`), and the slot menu's key-label place (`SlotContextMenu.tsx`).
      {...{ [FOCUS_SCOPE_ATTR]: PRESET_EDITOR_SCOPE }}
      role="region"
      aria-label={t('agentPresets.editorLabel', { name })}
      // Focusable, so a press on empty space puts the focus in the editor's scope for its keys.
      tabIndex={-1}
      data-agent-target={agentId}
      className="flex h-full min-h-0 flex-col gap-1 focus:outline-none"
    >
      <div className="flex shrink-0 items-center gap-1 px-1">
        <h2 className={EDITOR_TITLE}>{name}</h2>
        {view ? (
          <span className="shrink-0 truncate text-muted" style={{ fontSize: '11px' }}>
            {view.harness} · {t(MODE_WORDS[view.mode])}
          </span>
        ) : null}
        <Button small className="ml-auto" title={t('graphLinks.showInGraph')} onClick={showGraph}>
          <Network aria-hidden="true" />
          {t('graphLinks.graph')}
        </Button>
      </div>
      {read.error ? (
        <p role="alert" className="shrink-0" style={{ color: 'var(--cue-warning)' }}>
          {t('agentPresets.readFailed', { why: failureText(read.error) })}
        </p>
      ) : null}
      {blocks.error ? (
        <p role="alert" className="shrink-0" style={{ color: 'var(--cue-warning)' }}>
          {t('agentPresets.blocksFailed', { why: failureText(blocks.error) })}
        </p>
      ) : null}
      {note !== null ? (
        <p role="alert" className="shrink-0" style={{ color: 'var(--cue-warning)' }}>
          {note}
        </p>
      ) : null}
      <ProblemList rows={listed} notices={noticeLines} canPress={canPress} onPress={pressProblem} />
      {/* The result line of the last ⇐ or relink, the open add / relink popover and the detach-default confirmation. */}
      {presetEdits.layer}
      {view ? (
        <RowViewContext.Provider value={rowView}>
          <div className="min-h-0 flex-1 overflow-auto">
            <section aria-label={t('agentPresets.areaWorkingFolder')} data-agent-area="WorkingFolder" className="flex flex-col">
              <AreaHead
                title={t('agentPresets.areaWorkingFolder')}
                folded={workingFolderFolded}
                buttonRef={heads.WorkingFolder}
                onToggle={() => fold('WorkingFolder', !workingFolderFolded)}
              />
              <div ref={bodies.WorkingFolder} hidden={workingFolderFolded}>
                <WorkspaceField
                  agentId={agentId}
                  cwd={view.cwd}
                  lock={view.workspace_lock ?? null}
                  focusRequested={fieldFocus}
                  onFocused={onFieldFocused}
                />
              </div>
            </section>
            <section aria-label={t('agentPresets.areaPresets')} data-agent-area="Presets" className="flex flex-col">
              <AreaHead
                title={t('agentPresets.areaPresets')}
                folded={presetsFolded}
                buttonRef={heads.Presets}
                onToggle={() => fold('Presets', !presetsFolded)}
              >
                {/* A backend that takes no preset has nothing to add to. `data-editor-section`: where the "+" popover anchors and
                      hands the focus back (`usePresetAdding` — the first button inside is "+"). */}
                {view.takes_presets ? (
                  <span data-editor-section="presets" className="flex">
                    <span className="flex items-center gap-1">
                      <SectionButtons title={t('agentPresets.areaPresets')} {...presetEdits.head} />
                    </span>
                  </span>
                ) : null}
              </AreaHead>
              <div ref={bodies.Presets} hidden={presetsFolded}>
                {!view.takes_presets ? (
                  <p className="px-1 text-muted">{t('agentPresets.takesNoPresets')}</p>
                ) : rows.length === 0 ? (
                  <p className="px-1 text-muted">{t('agentPresets.noPresets')}</p>
                ) : onReorder ? (
                  // ⋮⋮ · Alt+↑ / Alt+↓ move the attached presets (`built-in/presets/default.yaml` is no part of their order).
                  <ReorderScope lists={{ presets: attached, ...NO_LISTS }} dispatch={noEdit} onMove={move}>
                    {presetRows}
                  </ReorderScope>
                ) : (
                  presetRows
                )}
                {view.conflicts.map((conflict, i) => (
                  <p key={i} role="note" className="px-1" style={{ color: 'var(--cue-blocking)' }}>
                    {blockReasonText(conflict)}
                  </p>
                ))}
              </div>
            </section>
          </div>
        </RowViewContext.Provider>
      ) : !read.error ? (
        <p className="text-muted">{t('presetEditor.loading')}</p>
      ) : null}
      {card.layer}
    </div>
  )
}

/** An area's head: its name as a fold button (▾ open · ▸ folded) and, at the right end, what the area adds. */
function AreaHead({
  title,
  folded,
  buttonRef,
  onToggle,
  children,
}: {
  title: string
  folded: boolean
  buttonRef: RefObject<HTMLButtonElement | null>
  onToggle: () => void
  children?: ReactNode
}) {
  const Chevron = folded ? ChevronRight : ChevronDown
  return (
    <div className={SECTION_HEAD}>
      {/* The title cuts what is outside it: the margin is its own, and the button's focus ring is drawn inside. */}
      <h3 className={`-ml-1 ${SECTION_TITLE}`}>
        <SoftDisabledButton
          ref={buttonRef}
          aria-expanded={!folded}
          className="flex max-w-full items-center gap-1 rounded-[var(--radius-control)] px-1 py-0.5 hover:bg-[var(--row-hover-bg)] focus-visible:outline-offset-[-2px]"
          onClick={onToggle}
        >
          <Chevron size={14} aria-hidden="true" className="shrink-0" />
          <span className="truncate">{title}</span>
        </SoftDisabledButton>
      </h3>
      {children}
    </div>
  )
}
