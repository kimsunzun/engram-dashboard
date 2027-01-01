//! ★react-arborist revival (ADR-0072)★: children nest under their parent via parent_id (one level). Drag calls onMove → reparentProfile (§5 — human drag and LLM calls share the handle). No optimistic update: the backend broadcast
//!   redraws the list (same as rename). Row click, double-click, right-click menu, inline rename and the in-flight guard behave as in the flat list, inside NodeRenderer.
//!
//! ★State = shape, not color (icon)★ (ADR-0062): state stays distinguishable on e-ink (monochrome) by choosing the shape via statusGlyphIcon, not color literals. ◐ (awaiting input) is vocabulary only (no backend signal, never lit).
//!
//! ★Display name = display_name override ?? cwd basename (frontend-derived, ADR-0061 — `treeDisplayName`)★. cwd is not shown (name only).
//!
//! ★Owns only the ROW right-click menu (ADR-0064)★: a pane-background right-click bubbles to the parent unified slot menu (agent_list "create agent" = agentlist.createAgent command + common slot ops); only a row right-click is intercepted
//! with stopPropagation to show the item-targeted menu (activate/open, presets/graph/duplicate/rename, kill/delete — delete asks first, kill while the agent works (`stopAgent.ts`)) — the shared `ContextMenu`, also opened from the keyboard on the focused row
//!   (Menu key / Shift+F10). F2 and Del do on that row what its Rename and Delete do (`commands/agentTreeCommands.ts`). Actions flow only through agentClient / viewStore and the shell command wrappers
//!   (`libraryScreenCommand`, `launchBlocked`, `showInReferenceGraph`) — no raw invoke/ptyApi (ADR-0011).
//! Restart has no matching command → disabled as "coming soon".
//!
//! ★Other PCs' agents (ADR-0550)★: while another PC is listed the tree groups by PC (`pcTree.ts`), one level above the agents — every
//!   level this file reads is counted from the agents' own (`agentLevel`). Their rows are view only: no drag, rename, start, stop or open.

import {
  createContext,
  useCallback,
  useContext,
  useEffect,
  useId,
  useLayoutEffect,
  useRef,
  useState,
  useSyncExternalStore,
  type CSSProperties,
} from 'react'
import { TriangleAlert } from 'lucide-react'
import { Tree, type NodeApi, type NodeRendererProps, type RowRendererProps, type TreeApi } from 'react-arborist'

import { BusCommandError, LaunchRefusedError } from '../../api/agentClient'
import type { ProblemRow } from '../../api/busTypes'
import { agentClient } from '../../api/clientFactory'
import { showLaunchBlocked, type BlockAnchor } from '../../api/launchBlocked'
import { runLibraryScreenCommand } from '../../api/libraryScreenCommand'
import { AGENT_TREE_COMMANDS, attachAgentTreeKeys, offerAgentRowSelect, type AgentTreeKeyHandlers } from '../../commands/agentTreeCommands'
import { graphFailureText, showInReferenceGraph } from '../../commands/referenceGraphCommands'
import MoveUnderPicker from '../../device/MoveUnderPicker'
import { useCoarsePointer, useRowHeight } from '../../device/pointer'
import { tapOpens } from '../../device/tapOpen'
import { isMenuKey } from '../../lib/contextMenuKey'
import { copyText } from '../../lib/copyText'
import { handOverLaunch, loggable, onRefusedCreate, startingCreates, subscribeStartingCreates } from '../../lib/launchFeedback'
import { blockReasonParts, blockReasonText, blockReasonTooltip } from '../../lib/launchText'
import { displayOsPath } from '../../lib/osPath'
import { onlineText } from '../../lib/peerWords'
import { isNoAnswer } from '../../lib/refusalCode'
import { useAgentStore } from '../../store/agentStore'
import { usePeerStore } from '../../store/peerStore'
import { usePhoneLinkStore } from '../../store/phoneLinkStore'
import { currentViewId, selectView, useViewStore } from '../../store/viewStore'
import { refreshProfiles } from '../../store/eventBus'
import {
  activateShown,
  deleteShown,
  duplicateShown,
  moveShown,
  renameShown,
  stopShown,
  type AgentLists,
  type ShownByLists,
} from './mayFinish'
import { mergeTreeNodes, treeDisplayName, type AgentTreeNode } from './mergeTreeNodes'
import {
  isAgentRow,
  THIS_PC_ROW,
  withPcGroups,
  type MoreRow,
  type PcRow,
  type RemoteAgentRow,
  type TreeRow,
} from './pcTree'
import { rowMark } from './rosterMarks'
import { selectOpenTarget } from './selectOpenTarget'
import { showAgentHere } from './showAgentHere'
import { stopAsPerson } from './stopAgent'
import { BEFORE_LAUNCH_STATUS, glyphSpins, rowGlyphColor, rowGlyphIcon, rowPhase, statusGlyphColor, statusGlyphIcon } from './statusGlyph'
import { useRosterSummary, type RosterSummary } from './useRosterSummary'
import { useBlurOnDragRegionPress } from '../layout/titleRow/dragRegion'
import { ConfirmDialog } from '../ui/ConfirmDialog'
import ContextMenu, { type ContextMenuItem, type ContextMenuPlace } from '../ui/ContextMenu'
import { DIMMED } from '../ui/dimmed'
import { mayTakeFocus, modalOpen } from '../ui/modalStack'
import { focusOnBody, SLOT_ROOT_ATTR } from '../ui/returnFocus'
import { onScrollbar } from '../ui/scrollbarPress'
import { useDialogReturn } from '../ui/useDialogReturn'
import { t } from '../../i18n'
import { SLOT_FRAME_SELECTOR } from '../../keymap/areas'
import { useKeyLabels, usePlaceChain } from '../../keymap/labels'
import { provideWidgetHandler } from '../../keymap/widgetHandlers'
// Rotation of the "waiting for an answer" glyph (class `engram-glyph-spin`). The stylesheet owns the keyframes.
import './agentGlyph.css'

// The SSOT for the status mapping is statusGlyph.ts alone (split out so it can be measured headless without pulling in react-arborist); this re-export is only for existing `from './AgentList'` importers.
export { statusGlyphColor, statusGlyphIcon } from './statusGlyph'

/** Row right-click menu — react-arborist virtualization can unmount rows, so it holds only a primitive snapshot, not a NodeApi. */
type RowMenu = {
  at: ContextMenuPlace
  /** The row's id — for another PC's agent not an agent id (`pcTree.ts`). */
  agentId: string
  kind: 'running' | 'reserved' | 'remote'
}

/** The line of an agent action whose answer was lost, by action. */
type MayFinishKey =
  | 'agentTree.duplicateMayFinish'
  | 'agent.activateMayFinish'
  | 'agent.killMayFinish'
  | 'agent.cancelReservedMayFinish'
  | 'agent.renameMayFinish'
  | 'agent.reparentMayFinish'

/** A row's action failure, untranslated — the message is made where shown (`rowErrorText` · `rowErrorTooltip` · `rowErrorCause`) so it follows a language switch (ADR-0373). `err` is the raw error as text. */
type RowError =
  | {
      key:
        | 'agent.openFailedNoSlot'
        | 'agent.openFailedNoEmptySlot'
        | 'agent.stopReplaced'
        // On a row of another PC's agent.
        | 'agentTree.copyMailAddressFailed'
    }
  // It goes once the lists show that the action worked.
  | { key: MayFinishKey; shown: ShownByLists }
  | {
      key:
        | 'agent.activateFailed'
        | 'agent.openFailed'
        | 'agent.killFailed'
        | 'agent.cancelReservedFailed'
        | 'agent.renameFailed'
        | 'agent.reparentFailed'
        | 'agentTree.presetsFailed'
        | 'agentTree.duplicateFailed'
      err: string
      /** The cause alone — what the row writes for a finger (`rowErrorCause`); `err` is in the full line. */
      cause: string
    }
  // A launch block: its reasons, worded where shown (`launchText.ts`), never the daemon's text.
  | { key: 'agent.activateFailed'; reasons: ProblemRow[] }
  // CP3's wording (`graphFailureText`) — made from the error where shown, with the row's name.
  | { key: 'graphLinks.graphFailed'; error: unknown }

/** An open name field. `start` = the name it opened with; `byPerson` = a person opened it or has been in it: an agent's own takes no focus (ADR-0302). */
type NameEdit = { id: string; start: string; byPerson: boolean }

/** A refused start: its error, kept here because the next action on the row takes it out of the row's errors, and how many summary reads had begun then. */
type Refusal = { error: RowError; readsBegun: number }

/** The full failure on one line — the row's accessible description and the mark's name. */
function rowErrorText(error: RowError, node: AgentTreeNode): string {
  if (error.key === 'graphLinks.graphFailed') return graphFailureText({ agent: node.id }, treeDisplayName(node), error.error, errorText)
  if ('reasons' in error) return t(error.key, { err: error.reasons.map(blockReasonText).join(t('agentTree.blockReasonSeparator')) })
  return 'err' in error ? t(error.key, { err: error.err }) : t(error.key)
}

/** What the row's tooltip says of the failure, one entry per reason: a launch block in the words the roster mark has for it (`rosterMarks.ts`), else the full line. */
function rowErrorTooltip(error: RowError, node: AgentTreeNode): string[] {
  return 'reasons' in error ? error.reasons.map(blockReasonTooltip) : [rowErrorText(error, node)]
}

/**
 * What the row writes where the main pointer is a finger: the cause first, so a narrow tree cuts the action words, not the reason. A line with no cause
 * (an empty one too) and a graph line `graphFailureText` words whole (no empty area, ADR-0503 d7): the line.
 */
function rowErrorCause(error: RowError, node: AgentTreeNode): string {
  if (error.key === 'graphLinks.graphFailed') {
    // The reason is asked for only by a line that has one.
    const asked: { cause?: string } = {}
    const line = graphFailureText({ agent: node.id }, treeDisplayName(node), error.error, e => (asked.cause = causeOf(e)))
    return asked.cause || line
  }
  if ('reasons' in error) {
    return error.reasons
      .map(reason => t('agentTree.blockReasonCauseFirst', blockReasonParts(reason)))
      .join(t('agentTree.blockReasonSeparator'))
  }
  return ('cause' in error ? error.cause : '') || rowErrorText(error, node)
}

/** react-arborist row height and indent (px). */
const ROW_HEIGHT = 28
const INDENT = 12

/** T-110 · PRD OD8: a launch answered sooner than this shows no cue. */
export const LAUNCH_CUE_DELAY_MS = 300

/** An error's text for a row line — the refusal's own `CODE: text` for a bus or shell refusal. */
function errorText(e: unknown): string {
  return e instanceof Error ? e.message : String(e)
}

/**
 * An error's cause alone: without a typed refusal's `CODE: ` in front (a bus or shell refusal, `CommandFailure`) and without a
 * shell wrapper's `[command] ` tag (`referenceGraphCommands.ts` `shell`). '' = no cause.
 */
function causeOf(e: unknown): string {
  const text = errorText(e)
  const code = e instanceof Error && 'code' in e && typeof e.code === 'string' ? e.code : null
  const uncoded = code !== null && text.startsWith(`${code}: `) ? text.slice(code.length + 2) : text
  return uncoded.replace(/^\[[^\]\s]+\] /, '').trim()
}

/** The rectangle of `row` in CSS px of this window's client area — the block window's anchor. */
function anchorOf(row: HTMLElement): BlockAnchor {
  const rect = row.getBoundingClientRect()
  return { x: rect.left, y: rect.top, w: rect.width, h: rect.height }
}

/** What NodeRenderer reads from the AgentList render it belongs to — selection, in-flight set, row errors, launch cues, roster marks, edit target and draft, handlers. */
type AgentRowContextValue = {
  /** The selected row's id — an agent's, or another PC's agent row (`pcTree.ts`). */
  selectedAgentId: string | null
  /** The tree level of this PC's top agents: 0, or 1 under its group. */
  agentLevel: number
  busyIds: Set<string>
  errorById: Record<string, RowError>
  activationRejected: ReadonlyMap<string, Refusal>
  launchCueById: Record<string, 'quiet' | 'shown'>
  rosterSummary: RosterSummary['rows']
  /** Which summary read `rosterSummary` answers (`useRosterSummary.ts`). */
  summaryRead: number
  idPrefix: string
  editingId: string | null
  draft: string
  setDraft: (draft: string) => void
  inputRef: React.RefObject<HTMLInputElement | null>
  attachField: (field: HTMLInputElement | null) => void
  setSelectedAgent: (id: string | null) => void
  activateReserved: (agentId: string) => void
  openByTap: (node: AgentTreeNode) => void
  /** `byKey`: ended in the field, by Enter — the focus then goes to the row. */
  commitEdit: (agentId: string, byKey?: boolean) => void
  cancelEdit: () => void
  /** The field of `agentId` lost the focus. */
  leaveField: (agentId: string, field: HTMLInputElement) => void
  /** The field has the focus. */
  enterField: () => void
  openRowMenu: (row: AgentTreeNode | RemoteAgentRow, at: ContextMenuPlace) => void
}

const AgentRowContext = createContext<AgentRowContextValue | null>(null)

function useAgentRowContext(): AgentRowContextValue {
  const value = useContext(AgentRowContext)
  if (value === null) throw new Error('NodeRenderer rendered outside AgentRowContext')
  return value
}

/** ADR-0546 · ui-rules R10: the shared look of a tree row — hover, and the selection, drawn lighter while the tree does not hold the focus. */
function rowClass(selected: boolean, treeFocused: boolean): string {
  const look = selected ? (treeFocused ? ' row-selected' : ' row-selected-inactive') : ''
  return `h-full rounded-[var(--radius-control)] hover:bg-[var(--row-hover-bg)]${look}`
}

/** The id of the row whose tree item `el` is; `undefined` = it is none. */
function rowIdOf(el: Element): string | undefined {
  const row = el.querySelector<HTMLElement>(':scope > :is([data-agent-row], [data-remote-agent-row], [data-pc-row], [data-pc-more])')?.dataset
  return row?.agentRow ?? row?.remoteAgentRow ?? row?.pcRow ?? row?.pcMore
}

/** Between the parts of a row. */
const ROW_GAP_PX = 6

/** The layout every row shares; `depth` = levels of indent. No background or fixed colour here: it would beat the selected look. */
function rowStyle({ node, style, tree }: NodeRendererProps<TreeRow>, depth: number): CSSProperties {
  return {
    ...style, // react-arborist's own; its indent is replaced by paddingLeft below.
    display: 'flex',
    alignItems: 'center',
    gap: `${ROW_GAP_PX}px`,
    paddingLeft: `${4 + depth * INDENT}px`,
    paddingRight: '10px',
    fontFamily: 'var(--font-ui)',
    fontSize: '13px',
    userSelect: 'none',
    ...(node.isFocused && tree.hasFocus ? { outline: 'var(--row-focus-outline)', outlineOffset: -2 } : {}),
  }
}

/** ▾ / ▸ in a fixed width, so a row without one still aligns with the others. */
const TOGGLE_STYLE: CSSProperties = { width: '10px', flexShrink: 0, textAlign: 'center', fontSize: '9px', color: 'var(--text-muted)' }

/** A name cut with an ellipsis; paddingRight = room for italic overhang. */
const NAME_STYLE: CSSProperties = { minWidth: 0, overflow: 'hidden', textOverflow: 'ellipsis', whiteSpace: 'nowrap', paddingRight: '2px' }

/**
 * "Starting…" after a name: it gets only what the name leaves, so a narrow tree cuts the word first and the name keeps the width it had without it
 * (T-383). The gap before it is part of what is cut: the margin takes back the row's own, the indent stands for it.
 */
const CUE_STYLE: CSSProperties = {
  flex: '1 1 0px',
  minWidth: 0,
  marginLeft: `${-ROW_GAP_PX}px`,
  textIndent: `${ROW_GAP_PX}px`,
  overflow: 'hidden',
  textOverflow: 'ellipsis',
  whiteSpace: 'nowrap',
  color: 'var(--text-muted)',
  fontSize: '10px',
}

/** A failure in words at the row's end, cut to the row — only where the main pointer is a finger (`RowFailure`). */
const ROW_ERROR_STYLE: CSSProperties = {
  marginLeft: 'auto',
  color: 'var(--text-muted)',
  fontSize: '10px',
  flex: '0 1 auto',
  minWidth: 0,
  maxWidth: '60%',
  overflow: 'hidden',
  textOverflow: 'ellipsis',
  whiteSpace: 'nowrap',
}

/**
 * A row's failed action at its right end: a mark named by `line` — the reason is in the row's tooltip, which the row makes.
 * `markedElsewhere` = no mark here: the row's symbol says it (⊘) or the row waits.
 */
function RowFailure({ line, cause, markedElsewhere = false }: { line: string; cause: string; markedElsewhere?: boolean }) {
  // ui-rules R50, R43: with a mouse the mark, so the name keeps the width; a finger has no tooltip, so there the words stand at the end.
  if (useCoarsePointer()) {
    return (
      <span data-agent-row-error="1" style={ROW_ERROR_STYLE}>
        {cause}
      </span>
    )
  }
  if (markedElsewhere) return null
  return (
    <span
      data-agent-row-error="1"
      role="img"
      aria-label={line}
      style={{ display: 'flex', alignItems: 'center', marginLeft: 'auto', color: 'var(--cue-warning)', flexShrink: 0 }}
    >
      <TriangleAlert size={12} />
    </span>
  )
}

/** What a row's failures say to the keyboard: the element its treeitem names as its description (`RowDescriptionContext`). */
function RowDescription({ id, text }: { id: string; text: string }) {
  return (
    <span id={id} hidden>
      {text}
    </span>
  )
}

/**
 * A PC's group row: a press opens or closes it. It takes no selection and has no menu of its own (a right click gets the pane's). A PC that is
 * not connected dims its name and its rows' contents, not the whole row: that would fade the selected fill too.
 */
function PcRowView({ data, ...props }: NodeRendererProps<TreeRow> & { data: PcRow }) {
  const { node } = props
  const hasRows = data.children.length > 0
  // On a phone the group without a name is the PC it uses.
  const phonesPc = usePhoneLinkStore(s => s.link?.pc?.name)
  const name = data.name ?? phonesPc ?? t('pcLink.thisPc')
  // The word both screens use (`lib/peerWords.ts`); a connected PC, this one included, says nothing.
  const state = data.online === 'online' ? null : onlineText(data.online)
  return (
    <div
      data-pc-row={data.id}
      className={rowClass(false, false)}
      // What the other PC has to do is said whole, as in its settings row.
      title={state === null ? name : `${name} · ${data.online === 'refused' ? t('pcLink.stateRequested', { name }) : state}`}
      style={{ ...rowStyle(props, 0), fontSize: '12px', color: 'var(--text-muted)', cursor: hasRows ? 'pointer' : 'default' }}
      onClick={() => {
        if (hasRows) node.toggle()
      }}
    >
      <span aria-hidden="true" style={TOGGLE_STYLE}>
        {hasRows ? (node.isOpen ? '▾' : '▸') : ''}
      </span>
      <bdi style={{ ...NAME_STYLE, ...(state === null ? {} : DIMMED) }}>{name}</bdi>
      {state !== null && (
        <span data-pc-state={data.online} style={{ flexShrink: 0 }}>
          {state}
        </span>
      )}
    </div>
  )
}

/** An agent of another PC: its name and whether it ran there, as that PC last said. */
function RemoteAgentRowView({ data, ...props }: NodeRendererProps<TreeRow> & { data: RemoteAgentRow }) {
  const { selectedAgentId, setSelectedAgent, openRowMenu, errorById, idPrefix } = useAgentRowContext()
  const { node, tree } = props
  const selected = selectedAgentId === data.id
  // The words and shapes of this PC's own rows.
  const status = data.live ? 'Running' : 'Reserved'
  const glyph = statusGlyphIcon(status)
  const dimmed = data.connected ? {} : DIMMED
  // The one thing that can fail here is the copy.
  const failure = data.id in errorById ? t('agentTree.copyMailAddressFailed') : null
  return (
    <div
      data-remote-agent-row={data.id}
      data-selected={selected ? 'true' : 'false'}
      className={rowClass(selected, tree.hasFocus)}
      title={failure === null ? data.mail : `${failure}\n${data.mail}`}
      style={{
        ...rowStyle(props, node.level - 1),
        cursor: 'default',
        color: data.live ? 'var(--text)' : 'var(--text-muted)',
        fontStyle: data.live ? 'normal' : 'italic',
      }}
      onClick={() => setSelectedAgent(data.id)}
      onContextMenu={e => {
        e.preventDefault()
        e.stopPropagation() // The row's menu, not the pane's (ADR-0064).
        openRowMenu(data, { x: e.clientX, y: e.clientY })
      }}
    >
      <span style={TOGGLE_STYLE} />
      <span
        data-agent-glyph-shape={glyph.shape}
        role="img"
        aria-label={status}
        // Green says it runs now; of a PC that is not connected only the last list is known.
        style={{ display: 'flex', flexShrink: 0, color: data.connected ? statusGlyphColor(status) : 'var(--text-muted)', ...dimmed }}
      >
        <glyph.Icon size={12} fill={glyph.fill} />
      </span>
      <bdi style={{ ...NAME_STYLE, flex: 1, ...dimmed, ...(data.live ? {} : { fontStyle: 'italic' }) }}>{data.name}</bdi>
      {failure !== null && (
        <>
          <RowDescription id={`${idPrefix}-error-${data.id}`} text={failure} />
          <RowFailure line={failure} cause={failure} />
        </>
      )}
    </div>
  )
}

/** The agents a PC has beyond the ones the daemon sent. */
function MoreRowView({ data, ...props }: NodeRendererProps<TreeRow> & { data: MoreRow }) {
  return (
    <div
      data-pc-more={data.id}
      className="h-full"
      style={{ ...rowStyle(props, props.node.level - 1), cursor: 'default', color: 'var(--text-muted)' }}
    >
      {/* As wide as the toggle and the symbol of the rows above. */}
      <span style={{ width: '28px', flexShrink: 0 }} />
      <span style={{ ...NAME_STYLE, ...(data.connected ? {} : DIMMED) }}>{t('agentTree.moreAgents', { count: String(data.count) })}</span>
    </div>
  )
}

// Module level on purpose: react-arborist renders `renderNode` as a component type, so a renderer created inside AgentList would get a new identity — and remount every row — on every AgentList render (each rename keystroke, each store update).
function NodeRenderer(props: NodeRendererProps<TreeRow>) {
  const data = props.node.data
  switch (data.kind) {
    case 'pc':
      return <PcRowView {...props} data={data} />
    case 'remote':
      return <RemoteAgentRowView {...props} data={data} />
    case 'more':
      return <MoreRowView {...props} data={data} />
    default:
      return <AgentRowView {...props} data={data} />
  }
}

function AgentRowView({ data, ...props }: NodeRendererProps<TreeRow> & { data: AgentTreeNode }) {
  const { node, dragHandle, tree } = props
  const {
    selectedAgentId,
    agentLevel,
    busyIds,
    errorById,
    activationRejected,
    launchCueById,
    rosterSummary,
    summaryRead,
    idPrefix,
    editingId,
    draft,
    setDraft,
    inputRef,
    attachField,
    setSelectedAgent,
    activateReserved,
    openByTap,
    commitEdit,
    cancelEdit,
    leaveField,
    enterField,
    openRowMenu,
  } = useAgentRowContext()
  const isReserved = data.kind === 'reserved'
  const isBusy = busyIds.has(data.id)
  const rowError = errorById[data.id]
  const refusal = activationRejected.get(data.id)
  const hasChildren = data.children.length > 0
  // ★One verdict (phase) drives glyph, color and hover together★ (ADR-0173's property in the presentation layer): while waiting for an answer (`pending`) no status glyph is drawn; after activation is refused (`rejected`) it goes to the forbidden marker
  //   without waiting for the record or the observed process death. ★Keep a single in-flight channel★: `isBusy` is the existing marker for every request on this row (activate, kill, open, rename, move) — a second ledger could diverge from opacity/cursor.
  //   A launch also rides `isBusy`; its cue (`launchCueById`) only decides what the row shows meanwhile.
  const phase = rowPhase(isBusy, refusal !== undefined, launchCueById[data.id] ?? null)
  // Inside the cue delay the row keeps its look from before the launch (PRD OD8 — an answer sooner shows no cue): a reserved row's,
  //   though the roster may already list the agent with an optimistic `Running`.
  const launching = phase === 'launching'
  const shownStatus = launching ? BEFORE_LAUNCH_STATUS : data.status
  const shownReserved = isReserved || launching
  // ADR-0173 · Q7: the roster mark (⛔ / ⚠) with its hover lines — wording only from the kind table and the launch text (not hard-coded here).
  const mark = rowMark(rosterSummary.get(data.id), shownStatus, data.lastFailure, data.lastFailureReason)
  const markKind = mark?.kind ?? null
  const glyph = rowGlyphIcon(phase, data.status, data.lastFailure, markKind)
  // The launch cue's quiet span shows nothing new — not even the wait cursor or the dimming.
  const showsWait = phase === 'pending' || phase === 'starting'
  // The row's failures, the newest first: an action's, then the refused start's — ⊘ stays through other actions, so its reason does too.
  const actionError = rowError === refusal?.error ? undefined : rowError
  const failures = [actionError, refusal?.error].filter(error => error !== undefined)
  // Q7: a summary asked for after a launch block has its reasons fresher and says them instead. It says nothing of a refusal without
  //   block reasons (the daemon not connected), nor an older one of any refusal.
  const summarySaysRefusal =
    refusal !== undefined && 'reasons' in refusal.error && mark?.blockReasons === true && summaryRead > refusal.readsBegun
  const failureLines = failures.flatMap(error =>
    summarySaysRefusal && error === refusal.error ? mark.lines : rowErrorTooltip(error, data),
  )
  // A last-failure line beside a refusal goes: it is the daemon's record of it in other words, or of an older failure. Known limit: one of a
  //   later start that somebody else asked for goes too — the page cannot tell them apart.
  const markLines = refusal !== undefined && markKind === 'blocked' && !mark?.blockReasons ? [] : (mark?.lines ?? [])
  // The failures, the working folder (of a row that is not reserved), the mark's lines; no entry twice.
  const titleLines = [...new Set([...failureLines, ...(shownReserved ? [] : [displayOsPath(data.cwd)]), ...markLines])]
  // Hover follows the same phase — an old failure text appearing while waiting would make glyph and words disagree.
  const rowTitle =
    phase === 'starting'
      ? t('agentTree.starting')
      : phase === 'pending'
        ? t('agent.glyphPending')
        : titleLines.length > 0
          ? titleLines.join('\n')
          : t('agent.doubleClickToActivate')
  const editing = editingId === data.id
  // ADR-0505: Enter/Esc in the name field are the keymap's `agentlist > textInput` rows (`rename.commit` / `rename.cancel`,
  //   `keymap/coreBindings.ts`); the open field provides their handlers — from the row, so a row remounted by virtualization provides them again.
  useLayoutEffect(() => {
    const input = inputRef.current
    if (!editing || input === null) return
    const releaseCommit = provideWidgetHandler(input, 'rename.commit', () => commitEdit(data.id, true))
    const releaseCancel = provideWidgetHandler(input, 'rename.cancel', cancelEdit)
    return () => {
      releaseCommit()
      releaseCancel()
    }
  }, [editing, inputRef, commitEdit, cancelEdit, data.id])
  return (
    <div
      // Not while its name is edited: selecting text with the mouse would drag the row, and the edit would end.
      ref={editing ? undefined : dragHandle}
      data-agent-row={data.id}
      // ★Machine-readable channel for selection state★: background color alone is unreadable to CDP/LLM selectors (the "tree selection state" gap of `docs/tracking.md` T-77) and tests miss a color-only regression.
      //   ★Do not put `aria-selected` here★: this div has no role so it is invalid ARIA, and react-arborist already sets `role="treeitem" + aria-selected` on the parent row — if the two differ AT reads the outer value and the wrong state.
      data-selected={selectedAgentId === data.id ? 'true' : 'false'}
      className={rowClass(selectedAgentId === data.id, tree.hasFocus)}
      style={{
        ...rowStyle(props, node.level - agentLevel),
        cursor: showsWait ? 'wait' : 'pointer',
        color: shownReserved ? 'var(--text-muted)' : 'var(--text)',
        fontStyle: shownReserved ? 'italic' : 'normal',
        opacity: showsWait ? 'var(--row-waiting-opacity)' : 1,
        // The rename field shows the focus itself.
        ...(editing ? { outline: 'none' } : {}),
      }}
      // A double click on a running row does nothing (keeps AgentTree behavior); a finger's tap opens it (ui-rules R43).
      {...tapOpens(
        () => setSelectedAgent(data.id),
        () => {
          if (data.kind === 'reserved') activateReserved(data.id)
        },
        () => openByTap(data),
      )}
      // ★While editing, a key stops at this row div★: react-arborist's tree container (`default-container.tsx`) acts on Space, arrows, Home/End, PageUp/Down and type-ahead with `preventDefault` and
      //   `tree.focus`, moves focus on Tab/Shift+Tab, and opens siblings on `*`, eating typed keys and blurring the input — its `tree.isEditing` guard does not see our own `editingId`. On the row div, not the input: inside react-window virtualization a conditionally
      //   mounted <input>'s onKeyDown gets no synthetic keydown (React 19 delegation on the re-mounted root; seen in jsdom). The keymap's window capture listener runs before it, so Enter/Esc rows are unaffected.
      onKeyDown={e => {
        if (editingId !== data.id) return
        e.stopPropagation()
      }}
      // ★A row whose glyph diverged diverges on hover too (ADR-0173 — the reason on mouse-over)★: same verdict as the glyph (`rowMark`) so they cannot disagree. The order is at `rowTitle`.
      title={rowTitle}
      onContextMenu={e => {
        e.stopPropagation() // ★the row menu wins (ADR-0064)★: stop here so the parent unified slot menu does not appear.
        // ADR-0530: a menu takes the focus on open, and the rename field's blur commits the draft — so a context menu in the field opens
        //   no row menu (the field keeps its native one).
        if (inputRef.current?.contains(e.target as Node)) return
        e.preventDefault()
        openRowMenu(data, { x: e.clientX, y: e.clientY })
      }}
    >
      <span
        data-agent-toggle={hasChildren ? '1' : undefined}
        onClick={e => {
          if (!hasChildren) return
          e.stopPropagation()
          node.toggle()
        }}
        style={{ ...TOGGLE_STYLE, cursor: hasChildren ? 'pointer' : 'default' }}
      >
        {hasChildren ? (node.isOpen ? '▾' : '▸') : ''}
      </span>
      {/* State = icon shape (primary signal). ADR-0062: active (Running) gets *supplementary* green (--status-running theme var), others muted; the e-ink block neutralizes the variable → only the shape remains. No color literals in the component, variables only (ADR-0062 §44).
          ★Color is owned by the span's CSS color★: the icon's stroke and fill are both currentColor so they follow it — lucide's `color` prop sets only stroke, so a filled circle's fill would not follow.
          data-agent-glyph-shape = DOM observation surface: keeps the state readout textContent carried in the text-glyph days (an svg leaves no text).
          ★ADR-0173: the axes ride this spot★ — a row that is not up with a last failure or a roster mark gets the marker (shape=`blocked` / `warning`) **swapped in** instead of the state shape, and color/hover follow the same verdict. Not placing
          two glyphs side by side is the point of that decision, so the only second symbol beside it is the running row's omission ⚠ below (ADR-0503 d1). */}
      {/* ★role+aria-label are needed for the state to be heard★: without accessibility props lucide adds aria-hidden to the svg (node_modules/lucide-react) and the icon vanishes from the accessibility tree — without this a Running row and an Exited row
          would have the same readable name. */}
      <span
        data-agent-glyph="1"
        data-agent-glyph-shape={glyph.shape}
        // Rotation is owned by the stylesheet (agentGlyph.css) — attached only while waiting (this screen's wait, or a Preparing
        //   agent's runtime download — ADR-0475).
        className={showsWait || glyphSpins(glyph) ? 'engram-glyph-spin' : undefined}
        role="img"
        // ★The heard name stays the state vocabulary as is★: the mark's reasons are carried by the row `title` (hover), whose wording comes from `rowMark`; repeating them here could diverge across two surfaces.
        //   Machine reading (tests, CDP, LLM) is carried by `data-agent-glyph-shape` above as `blocked`. ★Exception while waiting★: `status` is then an optimistic value (`Running` right after the double-click), and reading it as is would revive by sound a lie already removed from the screen.
        aria-label={phase === 'pending' ? t('agent.glyphPending') : phase === 'starting' ? t('agentTree.starting') : shownStatus}
        aria-busy={showsWait ? true : undefined}
        style={{
          display: 'flex',
          alignItems: 'center',
          // ADR-0173: with a last failure or a roster mark and not up, glyph and color switch together to the marker — same verdict as `glyph` above.
          color: rowGlyphColor(phase, data.status, data.lastFailure, markKind),
          flexShrink: 0,
        }}
      >
        <glyph.Icon size={12} fill={glyph.fill} />
      </span>
      {/* ADR-0503 d1: a running row's omissions (a codex terminal's) always show beside its status symbol, also while a request on
          the row is in flight — skipped rows stay hover-only. Not while a launch runs or was just refused: the row is not running then. */}
      {(phase === 'settled' || phase === 'pending') && mark?.beside && (
        <span
          data-agent-omission-mark="1"
          role="img"
          aria-label={mark.beside.join('\n')}
          title={mark.beside.join('\n')}
          style={{ display: 'flex', alignItems: 'center', color: 'var(--cue-warning)', flexShrink: 0 }}
        >
          <TriangleAlert size={12} />
        </span>
      )}
      {/* cwd is not shown (title only). */}
      {editing ? (
        <input
          data-agent-rename-input={data.id}
          className="row-own-fill"
          value={draft}
          // No autoFocus: scrolling draws the field again, and it would take the focus from where the person went (`editField`).
          ref={attachField}
          onChange={e => setDraft(e.target.value)}
          // Enter/Esc are keymap rows (handlers provided by this row, above); only the blur commit is the input's own.
          onBlur={e => leaveField(data.id, e.currentTarget)}
          onFocus={enterField}
          onClick={e => e.stopPropagation()}
          onDoubleClick={e => e.stopPropagation()}
          style={{
            flex: 1,
            minWidth: '3ch',
            maxWidth: '180px',
            font: 'inherit',
            color: 'var(--text)',
            background: 'var(--bg)',
            border: '1px solid var(--accent)',
            borderRadius: '2px',
            padding: '0 2px',
            outline: 'none',
          }}
        />
      ) : (
        <span
          data-agent-name="1"
          style={{ ...NAME_STYLE, flex: phase === 'starting' ? '0 1 auto' : 1 }}
        >
          {treeDisplayName(data)}
        </span>
      )}
      {/* PRD OD8: the cue is ⟳ "Starting…" on the row, the word right after the name. */}
      {phase === 'starting' && (
        // aria-hidden: the symbol's accessible name already says it — read once, not twice. Beside the name field it keeps its own width.
        <span data-agent-cue="starting" aria-hidden="true" style={editing ? { ...CUE_STYLE, flex: 'none' } : CUE_STYLE}>
          {t('agentTree.starting')}
        </span>
      )}
      {failures.length > 0 && (
        <RowDescription
          id={`${idPrefix}-error-${data.id}`}
          text={failures.map(error => rowErrorText(error, data)).join(t('agentTree.blockReasonSeparator'))}
        />
      )}
      {rowError !== undefined && (
        <RowFailure
          line={rowErrorText(rowError, data)}
          cause={rowErrorCause(rowError, data)}
          // ui-rules R50: a refused start that draws ⊘ has its mark.
          markedElsewhere={(actionError === undefined && glyph.shape === 'blocked') || showsWait}
        />
      )}
    </div>
  )
}

export default function AgentList() {
  const [rowMenu, setRowMenu] = useState<RowMenu | null>(null)
  const coarse = useCoarsePointer()
  const rowHeight = useRowHeight(ROW_HEIGHT)
  /** The agent whose new parent is being chosen (`MoveUnderPicker`). */
  const [movingId, setMovingId] = useState<string | null>(null)
  /** The agent whose delete question is open. */
  const [deleting, setDeleting] = useState<string | null>(null)
  // Prefix of the ids a row's accessible description points at — unique per tree (two trees can show the same agent).
  const idPrefix = useId()
  // ★react-arborist (react-window) requires explicit width/height★: track the container's measured size with ResizeObserver; jsdom has no ResizeObserver, so the initial value is non-zero and rows draw from the first render (tests observe data-agent-row).
  const treeContainerRef = useRef<HTMLDivElement>(null)
  const [dimensions, setDimensions] = useState({ width: 240, height: 400 })
  // ★ref = authoritative double-fire guard, state (busyIds) = visuals (disabled/opacity)★: a useState guard alone lets a fast double-click pass twice before the re-render commits (stale closure with busyIds empty);
  //   a ref is synchronously mutable and blocks the same-tick second call.
  const busyRef = useRef<Set<string>>(new Set())
  const [busyIds, setBusyIds] = useState<Set<string>>(new Set())
  // Action failure — there is no toast/StatusBar, so it shows at its row (ui-rules R50).
  const [errorById, setErrorById] = useState<Record<string, RowError>>({})
  // ★Rows whose activation was refused★ — the answer this screen received directly, not a stand-in for the "last failure" record: the backend optimistically raises status to Running once a session exists and leaves it until the process death is observed,
  //   so green stayed for seconds after the refusal was in hand; this map raises the forbidden marker immediately.
  //   ★Not merged with errorById★: that one holds any action's failure (kill/open/rename), so merging would make a row whose rename failed an "unopenable" item. Only the activation path writes here.
  //   A mark lasts until the next start; one with block reasons also goes once the block is gone (the effect below).
  const [activationRejected, setActivationRejected] = useState<ReadonlyMap<string, Refusal>>(new Map())
  // T-110 · PRD OD8: a launch's cue per row — `quiet` until `LAUNCH_CUE_DELAY_MS` passes, then `shown` (⟳ "Starting…") until the reply.
  //   No cancel; the launch action stays disabled through `busyIds` from the press on.
  const [launchCueById, setLaunchCueById] = useState<Record<string, 'quiet' | 'shown'>>({})
  const launchCueTimers = useRef<Map<string, ReturnType<typeof setTimeout>>>(new Map())
  useEffect(() => {
    const timers = launchCueTimers.current
    return () => {
      for (const timer of timers.values()) clearTimeout(timer)
      timers.clear()
    }
  }, [])
  // The marks' source (`rosterMarks.ts`) and the `takes_presets` of the "Presets…" item (PRD OD9).
  const { rows: rosterSummary, read: summaryRead, readsBegun } = useRosterSummary()
  // CP5 `agentTree.select`: the tree's API (scroll) and the element that takes the keyboard focus.
  const treeRef = useRef<TreeApi<TreeRow> | undefined>(undefined)
  const treeHostRef = useRef<HTMLDivElement>(null)
  const rootRef = useRef<HTMLDivElement>(null)

  // ★Inline-edit local state (frontend-only draft, separate from the backend-authoritative name)★:
  //   renameProfile only on commit (Enter/blur).
  // ADR-0373: `start` = the name the edit started from — the "unchanged" check compares with this, not with a name derived again at
  //   commit, which can change under the edit (a language switch turns a blank-path name into another language's word).
  const [edit, setEdit] = useState<NameEdit | null>(null)
  const editingId = edit?.id ?? null
  const [draft, setDraft] = useState('')
  const inputRef = useRef<HTMLInputElement>(null)
  // The field as drawn now: scrolled out of view and back it is a new element, and the focus effect below runs for it.
  const [editField, setEditField] = useState<HTMLInputElement | null>(null)
  // ★Stable ref★: an inline callback ref re-attaches every render and breaks typing.
  const attachField = useCallback((field: HTMLInputElement | null) => {
    inputRef.current = field
    setEditField(field)
  }, [])
  /** The edit whose field has had the focus. */
  const focusedEdit = useRef<typeof edit>(null)
  // The field takes the focus when the edit opens, and again when it is drawn again: an edit the person left for another field has ended
  //   (the `focusin` below), so the focus is on the page body or on the field's own row then.
  // ★Here, not in the row★: react-arborist focuses the element of its focused row as that is drawn, and the blur would end the edit. A
  //   parent's effect runs after the row's, and `editField` changes only after the commit that drew the row.
  useEffect(() => {
    if (!edit?.byPerson || !editField?.isConnected) return
    const opened = focusedEdit.current !== edit
    focusedEdit.current = edit
    editField.focus({ preventScroll: !opened })
    if (opened) editField.select()
  }, [edit, editField])
  /** The agent whose rename a key in its field has just ended. */
  const endedByKey = useRef<string | null>(null)
  // The focus went with that field: to its row, so the arrow keys go on from there. Once the field is gone, not as the edit ends — focusing
  //   while it is drawn fires its blur, which would save what Esc drops.
  useEffect(() => {
    const id = endedByKey.current
    endedByKey.current = null
    const row = edit === null && id !== null ? rowElementOf(id)?.closest('[role="treeitem"]') : null
    if (document.activeElement !== document.body || !mayTakeFocus(row)) return
    row.focus({ preventScroll: true })
    if (id !== null && document.activeElement === row) treeRef.current?.focus(id, { scroll: false })
  }, [edit]) // eslint-disable-line react-hooks/exhaustive-deps
  /** What the listeners below read: the edit as last rendered. */
  const latestEdit = useRef<{ edit: typeof edit; commitEdit: AgentRowContextValue['commitEdit'] } | null>(null)
  // ★react-arborist's focused row is the one with the DOM focus★, whatever gave it that: a press whose click stops at the row's toggle or becomes a
  //   drag, a menu or a dialog that closes, the window coming back. Of itself it follows only its own keys and a row's click, and the row the keys act on
  //   would not be the one the person is at. Told by the page, not React, which hears no focus event during a commit.
  // An element that goes with the focus in it tells React of no blur. So where the focus lands next says that it was left:
  //   react-arborist would go on holding the focus and take it to its focused row when that is drawn again;
  //   a rename field scrolled out of the drawn window saves then, as leaving a drawn one does. One not focused yet (a rename opened on a row
  //   out of view) was not left. `inputRef`, not `editField`: on a redraw the row takes the focus before that state is set.
  useEffect(() => {
    const landed = (e: FocusEvent) => {
      const tree = treeRef.current
      const inTree = treeHostRef.current?.contains(e.target as Node) === true
      if (tree?.hasFocus && !inTree) tree.onBlur()
      const row = inTree ? rowIdOf(e.target as Element) : undefined
      if (row !== undefined && !tree?.isFocused(row)) tree?.focus(row, { scroll: false })
      const now = latestEdit.current
      if (now?.edit && inputRef.current === null && focusedEdit.current === now.edit) now.commitEdit(now.edit.id)
    }
    // Capture phase: a row stops its focus event (`AgentTreeRow`).
    document.addEventListener('focusin', landed, true)
    return () => {
      document.removeEventListener('focusin', landed, true)
      // The tree itself goes: no blur either.
      const now = latestEdit.current
      if (now?.edit) now.commitEdit(now.edit.id)
    }
  }, [])
  // Pressing the window-drag area (title row) also ends the edit — commit stays on onBlur.
  useBlurOnDragRegionPress(editingId !== null, inputRef)
  // A field without the focus tells of no blur when the person presses elsewhere: one an agent opened, or one that did not get the focus back after
  //   a dialog. One of a person's that is scrolled out of view is left by the focus (above).
  // A scroll bar is not elsewhere: the focus stays in the field, and with the field scrolled away the tree does not take it by its own bar.
  useEffect(() => {
    if (edit === null) return
    const onPress = (e: MouseEvent) => {
      if (modalOpen()) return
      const field = inputRef.current
      if (onScrollbar(e)) {
        const scrolledAway = field === null && edit.byPerson && focusOnBody() && treeHostRef.current?.contains(e.target as Node) === true
        if (scrolledAway || (field !== null && field === document.activeElement)) e.preventDefault()
        return
      }
      if (field === null ? edit.byPerson : field === document.activeElement || field.contains(e.target as Node)) return
      latestEdit.current?.commitEdit(edit.id)
    }
    window.addEventListener('mousedown', onPress, true)
    return () => window.removeEventListener('mousedown', onPress, true)
  }, [edit])

  const agents = useAgentStore(s => s.agents)
  const profiles = useAgentStore(s => s.profiles)
  const selectedAgentId = useAgentStore(s => s.selectedAgentId)
  const setSelectedAgent = useAgentStore(s => s.setSelectedAgent)
  // ★Draw nothing in the tree area until both have arrived★: an empty array cannot tell "not received yet" from "really empty" (a new window briefly showed the empty-list notice). Drawing from only one is wrong — display name and parent grouping come
  //   from profiles, and without the roster a running agent looks reserved. A daemon connection failure is shown by the window-level `ConnectionNotice` (the two flags of ADR-0148).
  const listLoaded = useAgentStore(s => s.agentsLoaded && s.profilesLoaded)

  const forest: AgentTreeNode[] = mergeTreeNodes(profiles, agents)
  // This PC's agents, flattened for the empty state, the menu and the row select (one level, so roots + each children). react-arborist walks `rows`.
  const flatRows: AgentTreeNode[] = forest.flatMap(n => [n, ...n.children])
  // ADR-0550: the other PCs' agents — no group while none is listed.
  const listedPcs = usePeerStore(s => s.listedPcs)
  const agentsByPc = usePeerStore(s => s.agentsByPc)
  const rows = withPcGroups(forest, listedPcs, agentsByPc)
  const grouped = listedPcs.length > 0
  const agentLevel = grouped ? 1 : 0
  const remoteAgents: RemoteAgentRow[] = grouped
    ? rows.flatMap((pc): TreeRow[] => pc.children).filter(row => row.kind === 'remote')
    : []
  // The row select offered to `agentTree.select` reads the rows of the latest render.
  const flatRowsRef = useRef(flatRows)
  flatRowsRef.current = flatRows

  useEffect(
    () =>
      offerAgentRowSelect((agentId, focus) => {
        // A tree in a hidden tab stays mounted with `display: none` (ADR-0056 keep-alive) — it renders no box, and the person cannot see it.
        const host = treeHostRef.current
        if (!host || host.getClientRects().length === 0) return false
        const tree = treeRef.current
        if (!tree || !flatRowsRef.current.some(row => row.id === agentId)) return false
        setSelectedAgent(agentId)
        // A row under a collapsed parent: open its parents first. react-arborist's `select` checks the row among the rows shown
        //   before its redraw and selects nothing for a hidden one, so the selection is set directly.
        tree.openParents(agentId)
        tree.setSelection({ ids: [agentId], anchor: agentId, mostRecent: agentId })
        if (focus) {
          // The focus first: entering the tree puts its keyboard position on the row it had, and `focus` then moves it to this row
          //   (scrolling to it), so the arrow keys go on from here.
          host.querySelector<HTMLElement>('[role="tree"]')?.focus()
          tree.focus(agentId)
        } else {
          void tree.scrollTo(agentId)
        }
        return true
      }),
    [setSelectedAgent],
  )

  useEffect(() => {
    const el = treeContainerRef.current
    if (!el || typeof ResizeObserver === 'undefined') return
    const ro = new ResizeObserver(entries => {
      const { width, height } = entries[0].contentRect
      // Ignore 0 (before layout / at unmount) — keep the last valid size.
      if (width > 0 && height > 0) setDimensions({ width: Math.floor(width), height: Math.floor(height) })
    })
    ro.observe(el)
    return () => ro.disconnect()
  }, [])

  // ★Close the menu when the target disappears★: rowMenu outlives its row (kill/deleteProfile/last agent removed → empty transition); once the target leaves the rows reset to null so a menu aimed at a departed agentId is never rendered.
  useEffect(() => {
    if (rowMenu && ![...flatRows, ...remoteAgents].some(r => r.id === rowMenu.agentId)) setRowMenu(null)
  }, [rowMenu, flatRows, remoteAgents])

  // The stopped agent the delete question is about, as the tree has it now: a rename made elsewhere shows in the question, and an agent
  //   deleted or started elsewhere takes the question away for good — only a stopped one can be deleted here.
  const deletingNode = deleting === null ? undefined : flatRows.find(r => r.id === deleting && r.kind === 'reserved')
  useLayoutEffect(() => {
    if (deleting !== null && deletingNode === undefined) setDeleting(null)
  })
  // The same for the agent whose new parent is being chosen: the question does not come back with its row.
  const moving = movingId === null ? undefined : flatRows.find(r => r.id === movingId)
  useLayoutEffect(() => {
    if (movingId !== null && moving === undefined) setMovingId(null)
  })
  const treeElement = () => treeHostRef.current?.querySelector<HTMLElement>('[role="tree"]') ?? null
  /** What takes a focus that has no row to go to: the tree, or with no agent left the slot, as F6 enters it (`ShownTabFocus.ts`). */
  const treeOrSlot = () => treeElement() ?? rootRef.current?.closest(SLOT_FRAME_SELECTOR)?.querySelector<HTMLElement>(`[${SLOT_ROOT_ATTR}]`) ?? null
  /** The rows as drawn, from top to bottom. */
  const shownOrder = () => treeRef.current?.visibleNodes.map(node => node.id) ?? []
  /**
   * The row of `id` left the tree and took the focus with it: it goes to the row after it in `order` (the one before, for the last row), as in the
   * preset editor (`removeRow`). A focus the person put elsewhere stays.
   */
  const focusHeir = ({ id, order }: { id: string; order: string[] }) => {
    const tree = treeRef.current
    const active = document.activeElement
    const treeEl = treeElement()
    if (!focusOnBody() && !(active === treeEl && tree?.focusedNode === null)) return
    const at = order.indexOf(id)
    const heir = [...order.slice(at + 1), ...order.slice(0, at).reverse()].find(other => tree?.get(other) != null)
    // The tree itself first, as in `agentTree.select`: the heir may be out of the drawn window.
    const target = treeOrSlot()
    if (mayTakeFocus(target)) target.focus()
    // Not in a hidden tab, where nothing takes the focus.
    if (heir !== undefined && treeEl?.contains(document.activeElement)) tree?.focus(heir)
  }
  // And for the agent being renamed: with its row gone nothing could end the edit, and nothing typed for it is sent.
  const editedGone = edit !== null && !flatRows.some(r => r.id === edit.id)
  // Read in render, while the tree has the rows of before.
  const editLeft = editedGone && edit.byPerson ? { id: edit.id, order: shownOrder() } : null
  useLayoutEffect(() => {
    if (!editedGone) return
    // The focus below must not end the edit as leaving its field does (the `focusin` above).
    focusedEdit.current = null
    setEdit(null)
    if (editLeft !== null) focusHeir(editLeft)
  }, [editedGone]) // eslint-disable-line react-hooks/exhaustive-deps
  // A row that leaves the tree with the focus on it, whoever took its agent away. Read in render, while it is still there.
  const active = document.activeElement
  const focusedRow = active !== null && treeHostRef.current?.contains(active) ? rowIdOf(active) : undefined
  const rowsBefore = focusedRow === undefined ? null : { id: focusedRow, order: shownOrder() }
  useLayoutEffect(() => {
    if (rowsBefore !== null && !treeRef.current?.get(rowsBefore.id)) focusHeir(rowsBefore)
  })
  /** The agent a confirmed delete was sent for, with the rows shown then: the focus can be on the page by then, its row scrolled out of the drawn window. */
  const deleted = useRef<{ id: string; order: string[] } | null>(null)
  // Ahead of `useDialogReturn`, which gives a focus lost with the row to the tree alone.
  useLayoutEffect(() => {
    const was = deleted.current
    if (was === null || !listLoaded || flatRows.some(r => r.id === was.id)) return
    deleted.current = null
    // A person's rename open on a row out of the drawn window leaves the focus on the body: the tree taking it would save a half-typed name.
    if (!edit?.byPerson) focusHeir(was)
  })
  useDialogReturn(deletingNode !== undefined || moving !== undefined, { fallback: treeOrSlot })

  const beginInFlight = (id: string): boolean => {
    if (busyRef.current.has(id)) return false
    busyRef.current.add(id)
    setBusyIds(prev => new Set(prev).add(id))
    return true
  }
  const endInFlight = (id: string) => {
    busyRef.current.delete(id)
    setBusyIds(prev => {
      const next = new Set(prev)
      next.delete(id)
      return next
    })
  }
  const markActivationRejected = (id: string, refusal: Refusal) => setActivationRejected(prev => new Map(prev).set(id, refusal))
  const clearActivationRejected = (id: string) =>
    setActivationRejected(prev => {
      if (!prev.has(id)) return prev // keep the reference = no needless re-render.
      const next = new Map(prev)
      next.delete(id)
      return next
    })
  const setError = (id: string, error: RowError) => setErrorById(prev => ({ ...prev, [id]: error }))
  const clearError = (id: string) =>
    setErrorById(prev => {
      if (!(id in prev)) return prev
      const next = { ...prev }
      delete next[id]
      return next
    })
  // For good, as state and not a filter while drawing: a list that changes back brings no line back.
  useLayoutEffect(() => {
    if (!listLoaded) return
    const settled = Object.entries(errorById).filter(([, error]) => 'shown' in error && error.shown({ agents, profiles }))
    if (settled.length === 0) return
    setErrorById(prev => {
      const next = { ...prev }
      for (const [id, error] of settled) if (next[id] === error) delete next[id]
      return next
    })
  }, [errorById, agents, profiles, listLoaded])
  // A launch block says "this preset cannot be used now", so it ends when the daemon no longer finds it: by a summary asked for after the
  //   refusal — an older one can still be from before the block. An agent the summary does not list keeps its mark.
  useLayoutEffect(() => {
    const ended: Array<[string, Refusal]> = []
    for (const [id, block] of activationRejected) {
      const row = rosterSummary.get(id)
      if ('reasons' in block.error && summaryRead > block.readsBegun && row !== undefined && row.severity !== 'blocked') ended.push([id, block])
    }
    if (ended.length === 0) return
    setActivationRejected(prev => {
      const next = new Map(prev)
      for (const [id, block] of ended) if (next.get(id) === block) next.delete(id)
      return next
    })
    setErrorById(prev => {
      const next = { ...prev }
      // Not the text another action has put there since.
      for (const [id, block] of ended) if (next[id] === block.error) delete next[id]
      return next
    })
  }, [activationRejected, rosterSummary, summaryRead])
  /** The lists an action starts from (`mayFinish.ts`). */
  const listsNow = (): AgentLists => useAgentStore.getState()

  /**
   * Whether `e` is a lost answer (past the shell's wait, the connection dropped): the action may have been applied, so the row says that
   * instead of "failed", until the lists show that it was (`shown`), and the profile list is read again. `false` = a real failure, left to
   * the caller.
   */
  const answerLost = (agentId: string, tag: string, e: unknown, key: MayFinishKey, shown: ShownByLists): boolean => {
    if (!isNoAnswer(e)) return false
    setError(agentId, { key, shown })
    refreshProfiles().catch(err => console.error(`[refreshProfiles] after ${tag} agent=${agentId}`, err))
    return true
  }

  // Activate a reserved node (spawnProfile) — same restore UX as AgentTree.
  // ★Make the row say what the answer says★: double-click → `pending` (spinner) until the answer arrives → on refusal `rejected` (forbidden marker) at once, on success drop the marker and return to the usual status glyph. Green only after activation actually succeeded.
  // `started` runs once the start succeeded, with the row free again.
  const activateReserved = (agentId: string, started?: () => void) => {
    if (!beginInFlight(agentId)) return
    clearError(agentId)
    // Retry start = the last refusal is no longer the current fact (the launch cue takes its place).
    clearActivationRejected(agentId)
    beginLaunchCue(agentId)
    const shown = activateShown(agentId)
    // The cue and the lock end with the launch reply; the profile re-read after a start runs on its own.
    const endLaunch = () => {
      endLaunchCue(agentId)
      endInFlight(agentId)
    }
    // ADR-0491: the reply's launch notices and block reasons reach the screen's consumer (T-112).
    handOverLaunch(agentId, agentClient.spawnProfile(agentId, false)).then(
      () => {
        endLaunch()
        started?.()
        refreshProfiles().catch(e => console.error(`[refreshProfiles] after spawnProfile agent=${agentId}`, e))
      },
      e => {
        endLaunch()
        console.error(`[spawnProfile] agent=${agentId}`, loggable(e))
        if (answerLost(agentId, 'spawnProfile', e, 'agent.activateMayFinish', shown)) return
        launchRefused(agentId, e, true)
      },
    )
  }

  /** The row of a refused start: the reason in its tooltip, the forbidden marker, and (`askWindow`) the block window for a launch block. */
  const launchRefused = (agentId: string, e: unknown, askWindow: boolean) => {
    // A launch block is written from its reasons, in the block window's words; any other refusal keeps its own text.
    const reasons = e instanceof LaunchRefusedError ? (e.blocked?.reasons ?? []) : []
    const error: RowError =
      reasons.length > 0
        ? { key: 'agent.activateFailed', reasons }
        : { key: 'agent.activateFailed', err: e instanceof LaunchRefusedError ? e.message : String(e), cause: causeOf(e) }
    setError(agentId, error)
    // The very spot that sets the row's failure — the glyph switches at the same moment (the two disagreeing was the defect).
    markActivationRejected(agentId, { error, readsBegun: readsBegun() })
    if (askWindow && reasons.length > 0) requestBlockWindow(agentId)
  }

  // ADR-0550 decision 1: "Create agent" starts what it made; a start refused once the agent was saved marks its row as a refused
  //   double-click does (one refused before that has no row and goes on a band, `commands/agentCommands.ts`). Every tree of this window
  //   marks it; one where the person can see the row asks for the block window (a second such tree gets the same window back) — with none, the
  //   band says it all, reasons included, and no window comes as well.
  const launchRefusedRef = useRef(launchRefused)
  launchRefusedRef.current = launchRefused
  useEffect(
    () =>
      onRefusedCreate((agentId, refusal) => {
        const inView = rowInView(agentId)
        launchRefusedRef.current(agentId, refusal, inView)
        return inView
      }),
    [],
  )

  const beginLaunchCue = (agentId: string) => {
    setLaunchCueById(prev => ({ ...prev, [agentId]: 'quiet' }))
    launchCueTimers.current.set(
      agentId,
      setTimeout(() => {
        launchCueTimers.current.delete(agentId)
        setLaunchCueById(prev => (prev[agentId] === 'quiet' ? { ...prev, [agentId]: 'shown' } : prev))
      }, LAUNCH_CUE_DELAY_MS),
    )
  }
  const endLaunchCue = (agentId: string) => {
    clearTimeout(launchCueTimers.current.get(agentId))
    launchCueTimers.current.delete(agentId)
    setLaunchCueById(prev => {
      if (!(agentId in prev)) return prev
      const next = { ...prev }
      delete next[agentId]
      return next
    })
  }

  // ADR-0550 decision 1: the row of an agent "Create agent" is starting waits as a double-clicked one does, until the create is answered.
  const starting = useSyncExternalStore(subscribeStartingCreates, startingCreates)
  /** The rows this tree waits on for a create — not those a double click here holds. */
  const createdWaits = useRef<Set<string>>(new Set())
  useLayoutEffect(() => {
    const waits = createdWaits.current
    for (const id of [...waits]) {
      if (starting.has(id)) continue
      waits.delete(id)
      endLaunchCue(id)
      endInFlight(id)
    }
    for (const id of starting) {
      if (waits.has(id) || !beginInFlight(id)) continue
      waits.add(id)
      beginLaunchCue(id)
    }
  }, [starting]) // eslint-disable-line react-hooks/exhaustive-deps

  // 12a hand-over (ADR-0497): a person's launch refused with block reasons asks the shell for that agent's block window beside the
  //   row. The row keeps its refusal display whatever the shell answers — `NotBlocked` and `NoWindow` (only `built-in/presets/default.yaml`
  //   attached) open nothing, and an opened window does not replace the row's ⛔ (TRD §2-4 6). A failed request is only logged:
  //   the refusal is already shown at the row (failure-reporting rule a).
  const requestBlockWindow = (agentId: string) => {
    const row = rowElementOf(agentId)
    showLaunchBlocked(agentId, row ? anchorOf(row) : null).then(
      answer => console.info(`[show_launch_blocked] agent=${agentId} shown=${answer.shown}`),
      (e: unknown) =>
        console.warn(
          `[show_launch_blocked] request failed agent=${agentId} code=${e instanceof BusCommandError ? e.code : e instanceof Error ? e.name : typeof e}`,
        ),
    )
  }

  /** The drawn row of `agentId`; null when it is scrolled out of the drawn window (react-arborist draws only what is in view). */
  const rowElementOf = (agentId: string): HTMLElement | null =>
    Array.from(treeHostRef.current?.querySelectorAll<HTMLElement>('[data-agent-row], [data-remote-agent-row]') ?? []).find(
      el => (el.dataset.agentRow ?? el.dataset.remoteAgentRow) === agentId,
    ) ?? null

  /** Whether the person can see the row of `agentId`: the tree is shown and the row's middle is inside it (react-arborist also draws rows past the edge). */
  const rowInView = (agentId: string): boolean => {
    const box = treeContainerRef.current
    const row = rowElementOf(agentId)
    // A tree in a hidden tab renders no box.
    if (box === null || row === null || box.getClientRects().length === 0) return false
    const { top, bottom } = box.getBoundingClientRect()
    const at = row.getBoundingClientRect()
    const middle = (at.top + at.bottom) / 2
    return middle >= top && middle <= bottom
  }

  // "Presets…" (agentPresets.open — one more preset slot per call), "Show in reference graph" (CP3) and "Duplicate" (agent.duplicate —
  //   the daemon names the copy). The LLM sends the same commands; a failure shows at the row (failure-reporting rule a).
  const rowRequest = (agentId: string, tag: string, request: () => Promise<unknown>, failed: (e: unknown) => RowError) => {
    if (!beginInFlight(agentId)) return
    clearError(agentId)
    request()
      .catch(e => {
        console.error(`[${tag}] agent=${agentId}`, e)
        setError(agentId, failed(e))
      })
      .finally(() => endInFlight(agentId))
  }
  const openPresets = (agentId: string) =>
    rowRequest(
      agentId,
      'agentPresets.open',
      () => runLibraryScreenCommand('agentPresets.open', { agent: agentId }),
      e => ({ key: 'agentTree.presetsFailed', err: errorText(e), cause: causeOf(e) }),
    )
  const showInGraph = (agentId: string) =>
    rowRequest(agentId, 'showInReferenceGraph', () => showInReferenceGraph({ agent: agentId }), error => ({
      key: 'graphLinks.graphFailed',
      error,
    }))
  const duplicate = (agentId: string) => {
    const shown = duplicateShown(agentId, listsNow())
    const reread = () => refreshProfiles().catch(e => console.error(`[refreshProfiles] after agent.duplicate agent=${agentId}`, e))
    rowRequest(
      agentId,
      'agent.duplicate',
      // The copy is made once the command answers; the profile re-read after it runs on its own — its failure is only logged,
      //   so a made copy never reads "Duplicate failed" (which would invite a second one). No answer (past the deadline, the
      //   connection lost) leaves the outcome open: the copy may still be made, so the row says so and the list is re-read.
      () =>
        agentClient.busCommand('agent.duplicate', { target: agentId }).then(
          () => void reread(),
          (e: unknown) => {
            if (isNoAnswer(e)) void reread()
            throw e
          },
        ),
      e => (isNoAnswer(e) ? { key: 'agentTree.duplicateMayFinish', shown } : { key: 'agentTree.duplicateFailed', err: errorText(e), cause: causeOf(e) }),
    )
  }

  // "Open" = assign this agent to the target slot of this window's active view.
  //   ★Target slot = selectOpenTarget (pure function)★: the focused slot by default; when focus is on a control slot (tree, etc.), an unknown content slot, or focus=null it falls back to the first empty slot instead of overwriting (safety net for the LayoutLeaf click-to-focus gate); with no empty slot nothing is assigned (never clobber).
  const openInFocusedSlot = (agentId: string) => {
    if (!beginInFlight(agentId)) return
    const vs = useViewStore.getState()
    const viewId = currentViewId()
    const view = selectView(vs, viewId)
    if (!viewId || !view) {
      setError(agentId, { key: 'agent.openFailedNoSlot' })
      endInFlight(agentId) // release the lock on early return too (prevents a permanent lock)
      return
    }
    const slotId = selectOpenTarget(view.layout, view.focusedSlotId, view.foreignSlots)
    if (!slotId) {
      setError(agentId, { key: 'agent.openFailedNoEmptySlot' })
      endInFlight(agentId)
      return
    }
    clearError(agentId)
    // The pick is never a terminal's slot, so one that took it since keeps it (ADR-0603).
    void vs
      .assignAgent(viewId, slotId, agentId, null)
      .catch(e => {
        console.error('[assignAgent]', e)
        setError(agentId, { key: 'agent.openFailed', err: String(e), cause: causeOf(e) })
      })
      .finally(() => endInFlight(agentId))
  }

  /** What a finger's tap does (`showAgentHere`). A stopped agent is started first, and stays unopened when the person went to another row, tab or slot meanwhile. */
  const openByTap = (node: AgentTreeNode) => {
    const show = () => {
      if (!beginInFlight(node.id)) return
      clearError(node.id)
      showAgentHere(node.id)
        .then(
          known => {
            if (!known) setError(node.id, { key: 'agent.openFailedNoSlot' })
          },
          e => {
            console.error('[showAgentHere]', e)
            setError(node.id, { key: 'agent.openFailed', err: String(e), cause: causeOf(e) })
          },
        )
        .finally(() => endInFlight(node.id))
    }
    if (node.kind === 'running') {
      show()
      return
    }
    const place = () => {
      const viewId = currentViewId()
      const focused = selectView(useViewStore.getState(), viewId)?.focusedSlotId
      return JSON.stringify([useAgentStore.getState().selectedAgentId, viewId, focused])
    }
    const tappedAt = place()
    activateReserved(node.id, () => {
      if (place() === tappedAt) show()
    })
  }

  const killAgentGuarded = (agentId: string) => {
    if (!beginInFlight(agentId)) return
    clearError(agentId)
    // The first request stops what the row stands for; the confirmed one names its incarnation, which the row may not have shown yet.
    const listed = listsNow().agents.find(a => a.id === agentId)?.epoch
    let shown = stopShown(agentId, [listed])
    stopAsPerson(agentId, epoch => (shown = stopShown(agentId, [epoch, listed])))
      .then(result => {
        if (result === 'replaced') setError(agentId, { key: 'agent.stopReplaced' })
      })
      .catch(e => {
        console.error('[kill]', e)
        if (answerLost(agentId, 'kill', e, 'agent.killMayFinish', shown)) return
        setError(agentId, { key: 'agent.killFailed', err: String(e), cause: causeOf(e) })
      })
      .finally(() => endInFlight(agentId))
  }

  // Cancel reservation (delete) — remove the reserved profile from the daemon (agentClient.deleteProfile); no other UI can delete a stale reserved profile.
  const cancelReserved = (agentId: string) => {
    if (!beginInFlight(agentId)) return
    clearError(agentId)
    deleted.current = { id: agentId, order: shownOrder() }
    const shown = deleteShown(agentId)
    agentClient
      .deleteProfile(agentId)
      .then(() => refreshProfiles())
      .catch(e => {
        console.error('[deleteProfile]', e)
        if (answerLost(agentId, 'deleteProfile', e, 'agent.cancelReservedMayFinish', shown)) return
        // Another delete may have been confirmed since.
        if (deleted.current?.id === agentId) deleted.current = null
        setError(agentId, { key: 'agent.cancelReservedFailed', err: String(e), cause: causeOf(e) })
      })
      .finally(() => endInFlight(agentId))
  }

  const parentOf = (childId: string): string | null => forest.find(root => root.children.some(c => c.id === childId))?.id ?? null
  // ★Drag reparent (ADR-0072 §5 — human drag and LLM calls share reparentProfile)★: react-arborist onMove gives dropParentId (null=root). No optimistic update — ReparentProfile → ProfileListUpdated redraws the forest. An invalid move (cycle/self/2-level/nonexistent parent)
  //   is rejected by the backend with Error → the tree keeps the old layout and the row shows the failure (`RowFailure`). A sync guard blocks duplicate fires from rapid clicks.
  const reparent = (childId: string, parentId: string | null) => {
    const node = flatRows.find(r => r.id === childId)
    const currentParentId = parentOf(childId)
    if (!node || currentParentId === parentId) return
    if (!beginInFlight(childId)) return
    clearError(childId)
    const shown = moveShown(childId, parentId)
    agentClient
      .reparentProfile(childId, parentId)
      .then(() => refreshProfiles())
      .catch(e => {
        console.error('[reparentProfile]', e)
        if (answerLost(childId, 'reparentProfile', e, 'agent.reparentMayFinish', shown)) return
        setError(childId, { key: 'agent.reparentFailed', err: String(e), cause: causeOf(e) })
      })
      .finally(() => endInFlight(childId))
  }

  // Starting a rename seeds the draft with the shown name. The row menu is closed by the caller.
  const beginEdit = (node: AgentTreeNode, byPerson = true) => {
    if (edit?.id === node.id) {
      // Still open (a window that is not the active one tells of no blur): a new object gives its field the focus again, with what was typed.
      setEdit({ ...edit, byPerson: edit.byPerson || byPerson })
    } else {
      // Another one still open is saved, as by leaving its field.
      if (edit !== null) commitEdit(edit.id)
      const name = treeDisplayName(node)
      setEdit({ id: node.id, start: name, byPerson })
      setDraft(name)
    }
    if (!byPerson) {
      void treeRef.current?.scrollTo(node.id)
      return
    }
    // Scrolls to the row, which out of the drawn window has no field to end the edit in, and makes it react-arborist's focused row:
    //   another one would take the focus from the field whenever scrolling draws it again.
    treeRef.current?.focus(node.id)
  }
  const cancelEdit = () => {
    endedByKey.current = editingId
    setEdit(null)
  }
  // ★Idempotent★: if editingId is not this row, return at once — stops Enter from re-firing commitEdit via unmount→blur (same as TabBar). Sync duplicate-fire blocking is beginInFlight(busyRef).
  // ★refreshProfiles() on success — symmetric with spawnProfile/deleteProfile★: the display name normally arrives via RenameProfile → ProfileListUpdated (no optimistic update), but a missed broadcast (reconnect window, lost event) would leave only this window stale;
  //   activateReserved/cancelReserved already re-pull the authoritative list on success. A normal broadcast re-applies the same full list — harmless and idempotent.
  const commitEdit = (agentId: string, byKey = false) => {
    if (edit?.id !== agentId) return
    const trimmed = draft.trim()
    if (byKey) endedByKey.current = agentId
    setEdit(null)
    if (trimmed.length === 0 || trimmed === edit.start) return
    if (!beginInFlight(agentId)) return
    clearError(agentId)
    const shown = renameShown(agentId, trimmed, listsNow())
    agentClient
      .renameProfile(agentId, trimmed)
      .then(() => refreshProfiles())
      .catch(e => {
        console.error('[renameProfile]', e)
        if (answerLost(agentId, 'renameProfile', e, 'agent.renameMayFinish', shown)) return
        setError(agentId, { key: 'agent.renameFailed', err: String(e), cause: causeOf(e) })
      })
      .finally(() => endInFlight(agentId))
  }
  latestEdit.current = { edit, commitEdit }
  // Not when another window came to the front — the page keeps its focused element then — nor when a dialog came up, which gives the focus back: the
  //   person has not left the field, and a half-typed name is not sent.
  const leaveField = (agentId: string, field: HTMLInputElement) => {
    if (document.activeElement !== field && !modalOpen()) commitEdit(agentId)
  }
  const enterField = () => {
    if (edit === null || edit.byPerson) return
    const entered = { ...edit, byPerson: true }
    // It has the focus already, and the caret where the press put it.
    focusedEdit.current = entered
    setEdit(entered)
    // The row react-arborist holds as focused may be another one: drawn again by a scroll, it would take the focus from the field, which saves the name.
    treeRef.current?.onBlur()
  }

  /**
   * The row a key acts on: the one with the DOM focus, also where a scroll has moved it just out of view. With the focus on the tree itself (a press on
   * the space under the rows) no row says so by itself: then the one drawn as focused, only if it is in view.
   */
  const keyRow = (): string | undefined => {
    const active = document.activeElement
    if (active === null || !treeHostRef.current?.contains(active)) return undefined
    if (active !== treeElement()) return rowIdOf(active)
    const tree = treeRef.current
    const focused = tree?.hasFocus ? tree.focusedNode?.id : undefined
    return focused !== undefined && rowInView(focused) ? focused : undefined
  }
  /** The agent a key or command acts on: `agentId`'s row while the tree is shown, absent = the key's (`keyRow`). Only this PC's. */
  const keyTarget = (agentId: string | undefined): AgentTreeNode | undefined => {
    // A tree in a hidden tab renders no box.
    if (agentId !== undefined && !treeHostRef.current?.getClientRects().length) return undefined
    const id = agentId ?? keyRow()
    return flatRows.find(r => r.id === id)
  }
  const treeKeys = useRef<AgentTreeKeyHandlers>(null!)
  treeKeys.current = {
    naming: () => edit?.byPerson === true,
    rename: (agentId, byPerson) => {
      const node = keyTarget(agentId)
      if (node === undefined || busyRef.current.has(node.id)) return false
      beginEdit(node, byPerson)
      return true
    },
    delete: () => {
      const node = keyTarget(undefined)
      if (node?.kind !== 'reserved' || busyRef.current.has(node.id)) return false
      setDeleting(node.id)
      return true
    },
  }
  useEffect(() => attachAgentTreeKeys(treeKeys), [])
  const keyLabels = useKeyLabels()
  const keyPlace = usePlaceChain(rootRef)

  const openRowMenu = (row: AgentTreeNode | RemoteAgentRow, at: ContextMenuPlace) => {
    setSelectedAgent(row.id)
    // What a screen reader hears as selected is the row painted so.
    treeRef.current?.setSelection({ ids: [row.id], anchor: row.id, mostRecent: row.id })
    setRowMenu({ at, agentId: row.id, kind: row.kind })
  }
  const copyMailAddress = (rowId: string) => {
    const mail = remoteAgents.find(row => row.id === rowId)?.mail
    if (mail === undefined) return
    clearError(rowId)
    void copyText(mail, 'agentTree').then(ok => {
      if (!ok) setError(rowId, { key: 'agentTree.copyMailAddressFailed' })
    })
  }
  const menuNode = rowMenu ? flatRows.find(r => r.id === rowMenu.agentId) : undefined
  // PRD OD6 order: Presets… · Show in reference graph · Duplicate — both row kinds. "Presets…" is left out for an agent whose
  //   backend takes no preset (OD9 — the summary row says so; no row yet = offered); "Presets…" and "Duplicate" for a running agent
  //   with no profile (an ad-hoc start — neither has a profile to act on).
  const presetItems = (agentId: string): ContextMenuItem[] => {
    const hasProfile = menuNode?.hasProfile ?? false
    const busy = busyIds.has(agentId)
    return [
      ...(hasProfile && rosterSummary.get(agentId)?.takes_presets !== false
        ? [{ id: 'presets', label: t('agentTree.presets'), disabled: busy, onSelect: () => openPresets(agentId) }]
        : []),
      { id: 'showInGraph', label: t('agentTree.showInGraph'), disabled: busy, onSelect: () => showInGraph(agentId) },
      ...(hasProfile ? [{ id: 'duplicate', label: t('agentTree.duplicate'), disabled: busy, onSelect: () => duplicate(agentId) }] : []),
    ]
  }
  /** The agents `agentId` can go under. */
  const moveTargets = (agentId: string): AgentTreeNode[] => forest.filter(root => root.hasProfile && root.id !== agentId)
  // ADR-0546 · ui-rules R34: what opens the row, then what acts on the agent, then the item that ends it or, red, removes it — a separator between.
  const agentRowItems = (agentId: string, kind: 'running' | 'reserved'): ContextMenuItem[] => {
    const busy = busyIds.has(agentId)
    // ad-hoc (running without a profile) also opens the item, but if the backend says no-profile the row shows that error (not fabricated).
    const rename: ContextMenuItem = {
      id: 'rename',
      label: t('agent.rowRename'),
      keyLabel: keyLabels(AGENT_TREE_COMMANDS.rename, keyPlace) ?? undefined,
      disabled: busy || !menuNode,
      onSelect: () => menuNode && beginEdit(menuNode),
    }
    // What the drag does, for a finger, with the drag's own limits (`disableDrag`, `disableDrop`): one level, and both have a profile.
    const moveUnder: ContextMenuItem[] =
      coarse && menuNode !== undefined && menuNode.hasProfile && menuNode.children.length === 0
        ? [
            {
              id: 'moveUnder',
              label: t('touch.moveUnder'),
              disabled: busy || (parentOf(agentId) === null && moveTargets(agentId).length === 0),
              onSelect: () => setMovingId(agentId),
            },
          ]
        : []
    const [firstPreset, ...otherPresets] = presetItems(agentId)
    const presets = [{ ...firstPreset, separatorBefore: true }, ...otherPresets]
    if (kind === 'reserved') {
      return [
        { id: 'activate', label: t('agent.rowActivate'), disabled: busy, onSelect: () => activateReserved(agentId) },
        ...presets,
        rename,
        ...moveUnder,
        {
          id: 'cancelReserved',
          label: t('agent.rowCancelReserved'),
          danger: true,
          separatorBefore: true,
          disabled: busy,
          keyLabel: keyLabels(AGENT_TREE_COMMANDS.delete, keyPlace) ?? undefined,
          // It asks every time: a deleted agent cannot be brought back.
          onSelect: () => setDeleting(agentId),
        },
      ]
    }
    return [
      { id: 'open', label: t('agent.rowOpen'), disabled: busy, onSelect: () => openInFocusedSlot(agentId) },
      ...presets,
      rename,
      ...moveUnder,
      // ★Coming soon (no backend command)★: protocolClient has no dedicated restart command (only kill→re-spawn). Do not fabricate — wire it when a real command exists (ADR-0011).
      { id: 'restart', label: t('agent.rowRestart'), disabled: true },
      { id: 'kill', label: t('agent.rowKill'), separatorBefore: true, disabled: busy, onSelect: () => killAgentGuarded(agentId) },
    ]
  }
  // ADR-0373: `id` is the React key — a label is translated text and must not be one.
  const rowMenuItems: ContextMenuItem[] = !rowMenu
    ? []
    : rowMenu.kind === 'remote'
      ? [{ id: 'copyMail', label: t('agentTree.copyMailAddress'), onSelect: () => copyMailAddress(rowMenu.agentId) }]
      : agentRowItems(rowMenu.agentId, rowMenu.kind)

  /** The agent a node sits under, or is dropped on: `null` at the top — the tree's root, or this PC's group. */
  const agentOf = (node: NodeApi<TreeRow> | null | undefined): NodeApi<TreeRow> | null =>
    node == null || node.isRoot || node.data.kind === 'pc' ? null : node

  const rowContext: AgentRowContextValue = {
    selectedAgentId,
    agentLevel,
    busyIds,
    errorById,
    activationRejected,
    launchCueById,
    rosterSummary,
    summaryRead,
    idPrefix,
    editingId,
    draft,
    setDraft,
    inputRef,
    attachField,
    setSelectedAgent,
    activateReserved,
    openByTap,
    commitEdit,
    cancelEdit,
    leaveField,
    enterField,
    openRowMenu,
  }

  return (
    // ★Structure = label (fixed) outside + only the tree in the area below★ (same as AgentMonitoringPicker, ADR-0053): the label is a flex sibling outside the scroll so it stays fixed. react-arborist (react-window) owns its virtualized scroll,
    //   so it is not wrapped in ScrollArea (scroll-ownership conflict). ★Pane-background marker = this outer flex container (data-agent-list)★: a pane-background right-click bubbles to the parent unified slot menu (ADR-0064); only a row right-click is stopPropagation'd by the row handler.
    <div
      ref={rootRef}
      // ADR-0526: also the keymap's `agentlist` area marker (`src/keymap/areas.ts`), and the slot menu's key-label place
      //   (`SlotContextMenu.tsx`).
      data-agent-list="1"
      data-testid="agent-list"
      style={{
        flex: 1,
        minHeight: 0,
        height: '100%',
        display: 'flex',
        flexDirection: 'column',
        background: 'var(--bg-secondary)',
      }}
    >
      {/* Slot content label = user request. */}
      <div
        data-slot-label="agent-list"
        style={{
          flexShrink: 0,
          padding: '10px 12px 6px',
          background: 'var(--bg-secondary)',
          color: 'var(--text-muted)',
          fontFamily: 'var(--font-ui)',
          fontSize: '11px',
          fontWeight: 600,
          letterSpacing: '0.03em',
        }}
      >
        {t('agent.treeLabel')}
      </div>
      {/* ★The measuring area is always mounted★: the ResizeObserver effect above attaches only once at mount — inside a branch
          it never attaches in a window that came up unreceived / empty, and the tree stays at the initial size. */}
      <div ref={treeContainerRef} style={{ flex: 1, minHeight: 0, overflow: 'hidden', padding: '0 6px' }}>
        {!listLoaded ? null : flatRows.length === 0 && !grouped ? (
          // ★Empty list = a centering div instead of the tree★: react-arborist is not mounted — an empty state has no scroll/virtualization surface.
          <div
            className="engram-status-text"
            style={{
              height: '100%',
              display: 'flex',
              alignItems: 'center',
              justifyContent: 'center',
              color: 'var(--text-muted)',
              fontFamily: 'var(--font-ui)',
              fontSize: '12px',
            }}
          >
            {t('agent.emptyList')}
          </div>
        ) : (
          <div
            data-testid="agent-tree"
            ref={treeHostRef}
            onKeyDown={e => {
              const focused = treeRef.current?.focusedNode
              if (!focused || !isMenuKey(e.key, e.shiftKey)) return
              const row = focused.data
              // A PC or "N more" has no menu of its own: the key goes on, as a right click there does.
              if (!isAgentRow(row) && row.kind !== 'remote') return
              // Attached to the focused row's rectangle (under it, or above it clear of it); at the tree's top when that row is scrolled
              //   out of the drawn window. The Menu key's contextmenu should land in the menu, which swallows it (`ContextMenu.tsx`) —
              //   read from Chromium's code (sent on keyup) and the menu taking the focus as soon as it is shown; unverified in
              //   WebView2 (QA, live).
              const rowEl = rowElementOf(focused.id)
              if (rowEl) {
                const { left, top, right, bottom } = rowEl.getBoundingClientRect()
                openRowMenu(row, { rect: { left, top, right, bottom } })
              } else {
                const box = e.currentTarget.getBoundingClientRect()
                openRowMenu(row, { x: box.left, y: box.top })
              }
              e.preventDefault()
              e.stopPropagation()
            }}
          >
            <AgentRowContext.Provider value={rowContext}>
              <RowDescriptionContext.Provider value={agentId => (agentId in errorById || activationRejected.has(agentId) ? `${idPrefix}-error-${agentId}` : undefined)}>
                <Tree<TreeRow>
                  ref={treeRef}
                  // ADR-0602: goes to the box that scrolls, whose bar shows only while it does.
                  className="engram-scrollbar-hides"
                  data={rows}
                  idAccessor="id"
                  childrenAccessor="children"
                  width={dimensions.width}
                  height={dimensions.height}
                  rowHeight={rowHeight}
                  indent={INDENT}
                  openByDefault
                  // ★rename is our own right-click→inline input★: our draft state replaces react-arborist's built-in edit (onRename), so the built-in is off (no duplicate edit UI); multi-select is not needed → single select kept.
                  disableEdit
                  disableMultiSelection
                  renderRow={AgentTreeRow}
                  // ★Not draggable = a node without a profile (ADR-0072 drop guard)★: a running agent whose profile the list does not hold (yet) cannot be reparented and the backend rejects no-profile with Error — block the drag up front (reserved and running-with-profile are draggable).
                  //   A PC, another PC's agent and "N more" hold no profile either.
                  disableDrag={(data: TreeRow) => !('hasProfile' in data) || !data.hasProfile}
                  // ★One-level cap + has-profile + parent-invariant UI guard (ADR-0072)★ — three things blocked in the UI:
                  //   ① a drop onto a non-root parent (= under a child), or dropping a node that already has children under another node (both make two levels). A leaf also has children:[], so react-arborist sees it as isInternal and the center drop applies.
                  //   ② a drop with a profile-less node (ad-hoc) as parent — nothing can attach there.
                  //   ③ a drop onto the same parent as now (including root↔root reorder) — backend ordering is created_at based, so reorder is unsupported; react-arborist shows same-parent reorder as a valid drop but nothing happens, so disable it (onMove is already a no-op).
                  //   ★Root-drop normalization★: on a root drop canDrop gives parentNode as the internal root pseudo-node (isRoot, level=-1, data={id:ROOT_ID}), not null; so ② and ③ apply only to an agent parent (`agentOf`), and "the same parent" is judged by its id (top=null).
                  //   ④ with groups (ADR-0550) the top is this PC's group alone — not another PC, nor the space beside the groups.
                  disableDrop={({ parentNode, dragNodes }) => {
                    if (grouped && agentOf(parentNode) === null && parentNode?.id !== THIS_PC_ROW) return true
                    const parent = agentOf(parentNode)
                    return (
                      (parent !== null && parent.level > agentLevel) ||
                      (parent !== null && !('hasProfile' in parent.data && parent.data.hasProfile)) ||
                      dragNodes.some(n => Array.isArray(n.data.children) && n.data.children.length > 0) ||
                      (agentOf(dragNodes[0]?.parent)?.id ?? null) === (parent?.id ?? null)
                    )
                  }}
                  // ★Drag reparent = onMove (§5)★. Fires reparentProfile with dropParentId (null=root, also for this PC's group) (no optimistic update).
                  onMove={({ dragIds, parentId }) => {
                    // single drag assumed via disableMultiSelection — only [0] handled (revisit this line if multi-select is re-enabled).
                    if (dragIds.length !== 1) return
                    const childId = dragIds[0]
                    if (childId) reparent(childId, parentId === THIS_PC_ROW ? null : parentId)
                  }}
                >
                  {NodeRenderer}
                </Tree>
              </RowDescriptionContext.Provider>
            </AgentRowContext.Provider>
          </div>
        )}
      </div>

      {/* ── Row menu (right-click, or Menu key / Shift+F10 on the focused row) ── */}
      {rowMenu && (
        <ContextMenu
          {...rowMenu.at}
          items={rowMenuItems}
          markerPrefix="agent-row-menu"
          onClose={() => setRowMenu(null)}
        />
      )}
      {moving !== undefined && (
        <MoveUnderPicker
          name={treeDisplayName(moving)}
          current={parentOf(moving.id)}
          targets={moveTargets(moving.id).map(root => ({ id: root.id, name: treeDisplayName(root), cwd: displayOsPath(root.cwd) }))}
          onPick={parent => reparent(moving.id, parent)}
          onClose={() => setMovingId(null)}
        />
      )}
      {deletingNode !== undefined && (
        <ConfirmDialog
          testId="agent-delete"
          title={t('agent.deleteTitle', { name: treeDisplayName(deletingNode) })}
          body={t(deletingNode.children.length > 0 ? 'agent.deleteBodyWithChildren' : 'agent.deleteBody')}
          confirmLabel={t('agent.rowCancelReserved')}
          danger
          onAnswer={answer => {
            setDeleting(null)
            if (answer === 'confirm') cancelReserved(deletingNode.id)
          }}
        />
      )}
    </div>
  )
}

/** A row's accessible description: the id of the element holding its full failure line; undefined = no failure. */
const RowDescriptionContext = createContext<(agentId: string) => string | undefined>(() => undefined)

/**
 * The tree's row (react-arborist's `DefaultRow` with two attribute changes): a row without children has no `aria-expanded` —
 * every node carries `children: []` for the drop rule (`disableDrop`), so react-arborist calls each leaf an open parent; and a row
 * with a failure is described by its full line, which the row itself shows only as a mark and a tooltip, so the keyboard reaches it.
 */
function AgentTreeRow({ node, attrs, innerRef, children }: RowRendererProps<TreeRow>) {
  const describedBy = useContext(RowDescriptionContext)(node.id)
  const { 'aria-expanded': expanded, ...rest } = attrs
  return (
    <div
      {...rest}
      aria-expanded={node.data.children.length > 0 ? expanded : undefined}
      aria-describedby={describedBy}
      ref={innerRef}
      onFocus={e => e.stopPropagation()}
      // A PC and "N more" are no selection (`PcRowView`): the press puts the keyboard there and selects nothing, so what a screen reader
      //   hears as selected stays the row painted so.
      onClick={node.data.kind === 'pc' || node.data.kind === 'more' ? () => node.focus() : node.handleClick}
    >
      {children}
    </div>
  )
}
