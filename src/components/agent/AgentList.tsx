//! ★react-arborist revival (ADR-0072)★: children nest under their parent via parent_id (one level). Drag calls onMove → reparentProfile (§5 — human drag and LLM calls share the handle). No optimistic update: the backend broadcast
//!   redraws the list (same as rename). Row click, double-click, right-click menu, inline rename and the in-flight guard behave as in the flat list, inside NodeRenderer.
//!
//! ★State = shape, not color (icon)★ (ADR-0062): state stays distinguishable on e-ink (monochrome) by choosing the shape via statusGlyphIcon, not color literals. ◐ (awaiting input) is vocabulary only (no backend signal, never lit).
//!
//! ★Display name = display_name override ?? cwd basename (frontend-derived, ADR-0061 — `treeDisplayName`)★. cwd is not shown (name only).
//!
//! ★Owns only the ROW right-click menu (ADR-0064)★: a pane-background right-click bubbles to the parent unified slot menu (agent_list "create agent" = agentlist.createAgent command + common slot ops); only a row right-click is intercepted
//! with stopPropagation to show the item-targeted menu (activate/open/kill/presets/graph/duplicate/rename/delete) — the shared `ContextMenu`, also opened from the keyboard on the focused row
//!   (Menu key / Shift+F10). Actions flow only through agentClient / viewStore and the shell command wrappers
//!   (`libraryScreenCommand`, `launchBlocked`, `showInReferenceGraph`) — no raw invoke/ptyApi (ADR-0011).
//! Restart has no matching command → disabled as "coming soon".

import { createContext, useContext, useEffect, useId, useLayoutEffect, useRef, useState } from 'react'
import { TriangleAlert } from 'lucide-react'
import { Tree, type NodeRendererProps, type RowRendererProps, type TreeApi } from 'react-arborist'

import { BusCommandError, LaunchRefusedError } from '../../api/agentClient'
import type { ProblemRow } from '../../api/busTypes'
import { agentClient } from '../../api/clientFactory'
import { showLaunchBlocked, type BlockAnchor } from '../../api/launchBlocked'
import { runLibraryScreenCommand } from '../../api/libraryScreenCommand'
import { offerAgentRowSelect } from '../../commands/agentTreeCommands'
import { graphFailureText, showInReferenceGraph } from '../../commands/referenceGraphCommands'
import { isMenuKey } from '../../lib/contextMenuKey'
import { handOverLaunch, loggable } from '../../lib/launchFeedback'
import { blockReasonParts, blockReasonText } from '../../lib/launchText'
import { displayOsPath } from '../../lib/osPath'
import { isNoAnswer } from '../../lib/refusalCode'
import { useAgentStore } from '../../store/agentStore'
import { currentViewId, selectView, useViewStore } from '../../store/viewStore'
import { refreshProfiles } from '../../store/eventBus'
import { mergeTreeNodes, treeDisplayName, type AgentTreeNode } from './mergeTreeNodes'
import { rowMark } from './rosterMarks'
import { selectOpenTarget } from './selectOpenTarget'
import { BEFORE_LAUNCH_STATUS, glyphSpins, rowGlyphColor, rowGlyphIcon, rowPhase } from './statusGlyph'
import { useRosterSummary } from './useRosterSummary'
import { useBlurOnDragRegionPress } from '../layout/titleRow/dragRegion'
import ContextMenu, { type ContextMenuItem, type ContextMenuPlace } from '../ui/ContextMenu'
import { t } from '../../i18n'
import { provideWidgetHandler } from '../../keymap/widgetHandlers'
// Rotation of the "waiting for an answer" glyph (class `engram-glyph-spin`). The stylesheet owns the keyframes.
import './agentGlyph.css'

// The SSOT for the status mapping is statusGlyph.ts alone (split out so it can be measured headless without pulling in react-arborist); this re-export is only for existing `from './AgentList'` importers.
export { statusGlyphColor, statusGlyphIcon } from './statusGlyph'

/** Row right-click menu — react-arborist virtualization can unmount rows, so it holds only a primitive snapshot, not a NodeApi. */
type RowMenu = {
  at: ContextMenuPlace
  agentId: string
  kind: 'running' | 'reserved'
}

/** The line of an agent action whose answer was lost, by action. */
type MayFinishKey =
  | 'agent.activateMayFinish'
  | 'agent.killMayFinish'
  | 'agent.cancelReservedMayFinish'
  | 'agent.renameMayFinish'
  | 'agent.reparentMayFinish'

/** A row's action failure, untranslated — the message is made where shown (`rowErrorText`) so it follows a language switch (ADR-0373). `err` is the raw error as text. */
type RowError =
  | { key: 'agent.openFailedNoSlot' | 'agent.openFailedNoEmptySlot' | 'agentTree.duplicateMayFinish' | MayFinishKey }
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
      /** The cause alone — what the row writes first (the action and the code are in its hover, `err` in the full line). */
      cause: string
    }
  // A launch block: its reasons, worded where shown as the block window words them (`blockReasonText`), never the daemon's text.
  | { key: 'agent.activateFailed'; reasons: ProblemRow[] }
  // CP3's wording (`graphFailureText`) — made from the error where shown, with the row's name.
  | { key: 'graphLinks.graphFailed'; error: unknown }

/** The full line; `reasonJoin` = between block reasons — one per line in a hover, a visible separator on one line. */
function rowErrorText(error: RowError, node: AgentTreeNode, reasonJoin: string): string {
  if (error.key === 'graphLinks.graphFailed') return graphFailureText({ agent: node.id }, treeDisplayName(node), error.error, errorText)
  if ('reasons' in error) return t(error.key, { err: error.reasons.map(blockReasonText).join(reasonJoin) })
  return 'err' in error ? t(error.key, { err: error.err }) : t(error.key)
}

/**
 * What the row writes at the spot: the cause first, so a narrow tree cuts the action words, not the reason. A line with no cause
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
  return ('cause' in error ? error.cause : '') || rowErrorText(error, node, t('agentTree.blockReasonSeparator'))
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
  selectedAgentId: string | null
  busyIds: Set<string>
  errorById: Record<string, RowError>
  activationRejectedIds: Set<string>
  launchCueById: Record<string, 'quiet' | 'shown'>
  rosterSummary: ReturnType<typeof useRosterSummary>
  idPrefix: string
  editingId: string | null
  draft: string
  setDraft: (draft: string) => void
  inputRef: React.RefObject<HTMLInputElement | null>
  setSelectedAgent: (id: string | null) => void
  activateReserved: (agentId: string) => void
  commitEdit: (node: AgentTreeNode) => void
  cancelEdit: () => void
  openRowMenu: (node: AgentTreeNode, at: ContextMenuPlace) => void
}

const AgentRowContext = createContext<AgentRowContextValue | null>(null)

function useAgentRowContext(): AgentRowContextValue {
  const value = useContext(AgentRowContext)
  if (value === null) throw new Error('NodeRenderer rendered outside AgentRowContext')
  return value
}

// Module level on purpose: react-arborist renders `renderNode` as a component type, so a renderer created inside AgentList would get a new identity — and remount every row — on every AgentList render (each rename keystroke, each store update).
function NodeRenderer({ node, style, dragHandle }: NodeRendererProps<AgentTreeNode>) {
  const {
    selectedAgentId,
    busyIds,
    errorById,
    activationRejectedIds,
    launchCueById,
    rosterSummary,
    idPrefix,
    editingId,
    draft,
    setDraft,
    inputRef,
    setSelectedAgent,
    activateReserved,
    commitEdit,
    cancelEdit,
    openRowMenu,
  } = useAgentRowContext()
  const data = node.data
  const isReserved = data.kind === 'reserved'
  const isBusy = busyIds.has(data.id)
  const rowError = errorById[data.id]
  const err = rowError === undefined ? undefined : rowErrorText(rowError, data, '\n')
  const errDescription = rowError === undefined ? undefined : rowErrorText(rowError, data, t('agentTree.blockReasonSeparator'))
  const errCause = rowError === undefined ? undefined : rowErrorCause(rowError, data)
  const hasChildren = data.children.length > 0
  // ★One verdict (phase) drives glyph, color and hover together★ (ADR-0173's property in the presentation layer): while waiting for an answer (`pending`) no status glyph is drawn; after activation is refused (`rejected`) it goes to the forbidden marker
  //   without waiting for the record or the observed process death. ★Keep a single in-flight channel★: `isBusy` is the existing marker for every request on this row (activate, kill, open, rename, move) — a second ledger could diverge from opacity/cursor.
  //   A launch also rides `isBusy`; its cue (`launchCueById`) only decides what the row shows meanwhile.
  const phase = rowPhase(isBusy, activationRejectedIds.has(data.id), launchCueById[data.id] ?? null)
  // Inside the cue delay the row keeps its look from before the launch (PRD OD8 — an answer sooner shows no cue): a reserved row's,
  //   though the roster may already list the agent with an optimistic `Running`.
  const launching = phase === 'launching'
  const shownStatus = launching ? BEFORE_LAUNCH_STATUS : data.status
  const shownReserved = isReserved || launching
  // ADR-0173 · Q7: the roster mark (⛔ / ⚠) with its hover lines — wording only from the kind table and the launch text (not hard-coded here).
  const mark = rowMark(rosterSummary.get(data.id), shownStatus, data.lastFailure, data.lastFailureReason)
  const markKind = mark?.kind ?? null
  const glyph = rowGlyphIcon(phase, data.status, data.lastFailure, markKind)
  const hint = shownReserved ? t('agent.doubleClickToActivate') : displayOsPath(data.cwd)
  // A row with a working folder keeps it as the hover's first line; the mark's lines come after it.
  const markTitle = mark && mark.lines.length > 0 ? (shownReserved ? mark.lines : [hint, ...mark.lines]).join('\n') : null
  // Hover follows the same phase — an old failure text appearing while waiting would make glyph and words disagree.
  //   A row with a working folder: that and the mark's lines only — its action failure has its own hover and description
  //   (`err` below). A reserved row (Q7): the summary's block reasons first — fresher than its last action error.
  const rowTitle =
    phase === 'starting'
      ? t('agentTree.starting')
      : phase === 'pending'
        ? t('agent.glyphPending')
        : shownReserved
          ? ((mark?.blockReasons ? markTitle : null) ?? err ?? markTitle ?? hint)
          : (markTitle ?? hint)
  // The launch cue's quiet span shows nothing new — not even the wait cursor or the dimming.
  const showsWait = phase === 'pending' || phase === 'starting'
  const editing = editingId === data.id
  // ADR-0505: Enter/Esc in the name field are the keymap's `agentlist > textInput` rows (`rename.commit` / `rename.cancel`,
  //   `keymap/coreBindings.ts`); the open field provides their handlers — from the row, so a row remounted by virtualization provides them again.
  useLayoutEffect(() => {
    const input = inputRef.current
    if (!editing || input === null) return
    const releaseCommit = provideWidgetHandler(input, 'rename.commit', () => commitEdit(data))
    const releaseCancel = provideWidgetHandler(input, 'rename.cancel', cancelEdit)
    return () => {
      releaseCommit()
      releaseCancel()
    }
  }, [editing, inputRef, commitEdit, cancelEdit, data])
  return (
    <div
      ref={dragHandle}
      data-agent-row={data.id}
      // ★Machine-readable channel for selection state★: background color alone is unreadable to CDP/LLM selectors (the "tree selection state" gap of `docs/tracking.md` T-77) and tests miss a color-only regression.
      //   ★Do not put `aria-selected` here★: this div has no role so it is invalid ARIA, and react-arborist already sets `role="treeitem" + aria-selected` on the parent row — if the two differ AT reads the outer value and the wrong state.
      data-selected={selectedAgentId === data.id ? 'true' : 'false'}
      style={{
        ...style, // react-arborist virtualization position/height (top/height). Indent is reflected by paddingLeft below per level.
        display: 'flex',
        alignItems: 'center',
        gap: '6px',
        // Fix the toggle width so a leaf without a toggle still aligns its glyph with its parent.
        paddingLeft: `${12 + node.level * INDENT}px`,
        paddingRight: '12px',
        cursor: showsWait ? 'wait' : 'pointer',
        // ★Do not use `--surface-elevated`★: in light (#ffffff) and e-ink (#f0f0f0) it equals this panel background (`--bg-secondary`), so the selection mark vanishes (only dark differs, so a visual check misses it).
        //   Mixing in `--text` works because that token contrasts with the background by definition, so a difference remains in all three themes.
        background:
          selectedAgentId === data.id
            ? 'color-mix(in srgb, var(--text) 12%, var(--bg-secondary))'
            : 'transparent',
        fontFamily: 'var(--font-ui)',
        fontSize: '12px',
        color: shownReserved ? 'var(--text-muted)' : 'var(--text)',
        fontStyle: shownReserved ? 'italic' : 'normal',
        opacity: showsWait ? 0.6 : 1,
        userSelect: 'none',
      }}
      onClick={() => setSelectedAgent(data.id)}
      // Running row → no-op (keeps AgentTree behavior).
      onDoubleClick={() => {
        if (data.kind === 'reserved') activateReserved(data.id)
      }}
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
        style={{
          width: '10px',
          flexShrink: 0,
          textAlign: 'center',
          fontSize: '9px',
          color: 'var(--text-muted)',
          cursor: hasChildren ? 'pointer' : 'default',
        }}
      >
        {hasChildren ? (node.isOpen ? '▾' : '▸') : ''}
      </span>
      {/* State = icon shape (primary signal). ADR-0062: active (Running) gets *supplementary* green (--status-running theme var), others muted; the e-ink block neutralizes the variable → only the shape remains. No color literals in the component, variables only (ADR-0062 §44).
          ★Color is owned by the span's CSS color★: the icon's stroke and fill are both currentColor so they follow it — lucide's `color` prop sets only stroke, so a filled circle's fill would not follow.
          data-agent-glyph-shape = DOM observation surface: keeps the state readout textContent carried in the text-glyph days (an svg leaves no text).
          ★ADR-0173: the axes ride this spot★ — a row that is not up with a last failure or a roster mark gets the marker (shape=`blocked` / `warning`) **swapped in** instead of the state shape, and color/hover follow the same verdict. Not placing
          two glyphs side by side is the point of that decision, so the only second symbol is the running row's omission ⚠ below (ADR-0503 d1). */}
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
      {/* PRD OD8: the cue is ⟳ "Starting…" on the row, in words beside the symbol. */}
      {phase === 'starting' && (
        // aria-hidden: the symbol's accessible name already says it — read once, not twice.
        <span data-agent-cue="starting" aria-hidden="true" style={{ color: 'var(--text-muted)', fontSize: '10px', flexShrink: 0 }}>
          {t('agentTree.starting')}
        </span>
      )}
      {/* cwd is not shown (title only). */}
      {editing ? (
        <input
          data-agent-rename-input={data.id}
          value={draft}
          autoFocus
          ref={inputRef}
          onChange={e => setDraft(e.target.value)}
          // Enter/Esc are keymap rows (handlers provided by this row, above); only the blur commit is the input's own.
          onBlur={() => commitEdit(data)}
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
          // flex:1+minWidth:0 = fill the row width so ellipsis applies properly. paddingRight 2px = room for italic overhang.
          style={{
            flex: 1,
            minWidth: 0,
            overflow: 'hidden',
            textOverflow: 'ellipsis',
            whiteSpace: 'nowrap',
            paddingRight: '2px',
          }}
        >
          {treeDisplayName(data)}
        </span>
      )}
      {/* Failure-reporting rule a: the reason at the spot — the cause, cut to the row; the full line (action, code, cause) on hover and,
          for the keyboard, as the row's accessible description (`AgentTreeRow`). */}
      {errDescription && (
        <span id={`${idPrefix}-error-${data.id}`} hidden>
          {errDescription}
        </span>
      )}
      {err && (
        <span
          data-agent-row-error="1"
          title={err}
          style={{
            marginLeft: 'auto',
            color: 'var(--text-muted)',
            fontSize: '10px',
            flex: '0 1 auto',
            minWidth: 0,
            maxWidth: '60%',
            overflow: 'hidden',
            textOverflow: 'ellipsis',
            whiteSpace: 'nowrap',
          }}
        >
          {errCause}
        </span>
      )}
    </div>
  )
}

export default function AgentList() {
  const [rowMenu, setRowMenu] = useState<RowMenu | null>(null)
  // Prefix of the ids a row's accessible description points at — unique per tree (two trees can show the same agent).
  const idPrefix = useId()
  // ★react-arborist (react-window) requires explicit width/height★: track the container's measured size with ResizeObserver; jsdom has no ResizeObserver, so the initial value is non-zero and rows draw from the first render (tests observe data-agent-row).
  const treeContainerRef = useRef<HTMLDivElement>(null)
  const [dimensions, setDimensions] = useState({ width: 240, height: 400 })
  // ★ref = authoritative double-fire guard, state (busyIds) = visuals (disabled/opacity)★: a useState guard alone lets a fast double-click pass twice before the re-render commits (stale closure with busyIds empty);
  //   a ref is synchronously mutable and blocks the same-tick second call.
  const busyRef = useRef<Set<string>>(new Set())
  const [busyIds, setBusyIds] = useState<Set<string>>(new Set())
  // Action failure message — there is no toast/StatusBar, so it shows inline next to the row.
  const [errorById, setErrorById] = useState<Record<string, RowError>>({})
  // ★Rows whose activation was refused★ — the answer this screen received directly, not a stand-in for the "last failure" record: the backend optimistically raises status to Running once a session exists and leaves it until the process death is observed,
  //   so green stayed for seconds after the refusal was in hand; this set raises the forbidden marker immediately.
  //   ★Not merged with errorById★: that one holds any action's failure (kill/open/rename), so merging would make a row whose rename failed an "unopenable" item. Only the activation path writes here.
  const [activationRejectedIds, setActivationRejectedIds] = useState<Set<string>>(new Set())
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
  const rosterSummary = useRosterSummary()
  // CP5 `agentTree.select`: the tree's API (scroll) and the element that takes the keyboard focus.
  const treeRef = useRef<TreeApi<AgentTreeNode> | undefined>(undefined)
  const treeHostRef = useRef<HTMLDivElement>(null)

  // ★Inline-edit local state (frontend-only draft, separate from the backend-authoritative name)★:
  //   renameProfile only on commit (Enter/blur).
  const [editingId, setEditingId] = useState<string | null>(null)
  const [draft, setDraft] = useState('')
  // ADR-0373: the name the edit started from — the "unchanged" check compares with this, not with a name derived again at
  //   commit, which can change under the edit (a language switch turns a blank-path name into another language's word).
  const [draftStart, setDraftStart] = useState('')
  // ★Stable ref★: select() exactly once on entering edit — an inline callback ref re-attaches every render and breaks typing.
  const inputRef = useRef<HTMLInputElement>(null)
  useEffect(() => {
    if (editingId !== null) inputRef.current?.select()
  }, [editingId])
  // Pressing the window-drag area (title row) also ends the edit — commit stays on onBlur.
  useBlurOnDragRegionPress(editingId !== null, inputRef)

  const agents = useAgentStore(s => s.agents)
  const profiles = useAgentStore(s => s.profiles)
  const selectedAgentId = useAgentStore(s => s.selectedAgentId)
  const setSelectedAgent = useAgentStore(s => s.setSelectedAgent)
  // ★Draw nothing in the tree area until both have arrived★: an empty array cannot tell "not received yet" from "really empty" (a new window briefly showed the empty-list notice). Drawing from only one is wrong — display name and parent grouping come
  //   from profiles, and without the roster a running agent looks reserved. A daemon connection failure is shown by the window-level `ConnectionNotice` (the two flags of ADR-0148).
  const listLoaded = useAgentStore(s => s.agentsLoaded && s.profilesLoaded)

  const forest: AgentTreeNode[] = mergeTreeNodes(profiles, agents)
  // Flattened for tree presence/absence and menu staleness checks (one level, so roots + each children). react-arborist walks the forest directly.
  const flatRows: AgentTreeNode[] = forest.flatMap(n => [n, ...n.children])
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

  // ★Close the menu when the target disappears★: rowMenu outlives its row (kill/deleteProfile/last agent removed → empty transition); once the target leaves flatRows reset to null so a menu aimed at a departed agentId is never rendered.
  useEffect(() => {
    if (rowMenu && !flatRows.some(r => r.id === rowMenu.agentId)) setRowMenu(null)
  }, [rowMenu, flatRows])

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
  const markActivationRejected = (id: string) =>
    setActivationRejectedIds(prev => (prev.has(id) ? prev : new Set(prev).add(id)))
  const clearActivationRejected = (id: string) =>
    setActivationRejectedIds(prev => {
      if (!prev.has(id)) return prev // keep the reference = no needless re-render.
      const next = new Set(prev)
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

  /**
   * Whether `e` is a lost answer (past the shell's wait, the connection dropped): the action may have been applied, so the row says that
   * instead of "failed" and the profile list is read again. `false` = a real failure, left to the caller.
   */
  const answerLost = (agentId: string, tag: string, e: unknown, key: MayFinishKey): boolean => {
    if (!isNoAnswer(e)) return false
    setError(agentId, { key })
    refreshProfiles().catch(err => console.error(`[refreshProfiles] after ${tag} agent=${agentId}`, err))
    return true
  }

  // Activate a reserved node (spawnProfile) — same restore UX as AgentTree.
  // ★Make the row say what the answer says★: double-click → `pending` (spinner) until the answer arrives → on refusal `rejected` (forbidden marker) at once, on success drop the marker and return to the usual status glyph. Green only after activation actually succeeded.
  const activateReserved = (agentId: string) => {
    if (!beginInFlight(agentId)) return
    clearError(agentId)
    // Retry start = the last refusal is no longer the current fact (the launch cue takes its place).
    clearActivationRejected(agentId)
    beginLaunchCue(agentId)
    // The cue and the lock end with the launch reply; the profile re-read after a start runs on its own.
    const endLaunch = () => {
      endLaunchCue(agentId)
      endInFlight(agentId)
    }
    // ADR-0491: the reply's launch notices and block reasons reach the screen's consumer (T-112).
    handOverLaunch(agentId, agentClient.spawnProfile(agentId, false)).then(
      () => {
        endLaunch()
        refreshProfiles().catch(e => console.error(`[refreshProfiles] after spawnProfile agent=${agentId}`, e))
      },
      e => {
        endLaunch()
        console.error(`[spawnProfile] agent=${agentId}`, loggable(e))
        if (answerLost(agentId, 'spawnProfile', e, 'agent.activateMayFinish')) return
        // A launch block is written from its reasons, in the block window's words; any other refusal keeps its own text.
        const reasons = e instanceof LaunchRefusedError ? (e.blocked?.reasons ?? []) : []
        setError(
          agentId,
          reasons.length > 0
            ? { key: 'agent.activateFailed', reasons }
            : { key: 'agent.activateFailed', err: e instanceof LaunchRefusedError ? e.message : String(e), cause: causeOf(e) },
        )
        // The very spot that writes the failure at the row — the glyph switches at the same moment (the two disagreeing was the defect).
        markActivationRejected(agentId)
        if (reasons.length > 0) requestBlockWindow(agentId)
      },
    )
  }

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
    Array.from(treeHostRef.current?.querySelectorAll<HTMLElement>('[data-agent-row]') ?? []).find(el => el.dataset.agentRow === agentId) ??
    null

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
      e => (isNoAnswer(e) ? { key: 'agentTree.duplicateMayFinish' } : { key: 'agentTree.duplicateFailed', err: errorText(e), cause: causeOf(e) }),
    )
  }

  // "Open" = assign this agent to the target slot of this window's active view (reuses the existing assign path — same as AgentTree).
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
    void vs
      .assignAgent(viewId, slotId, agentId)
      .catch(e => {
        console.error('[assignAgent]', e)
        setError(agentId, { key: 'agent.openFailed', err: String(e), cause: causeOf(e) })
      })
      .finally(() => endInFlight(agentId))
  }

  const killAgentGuarded = (agentId: string) => {
    if (!beginInFlight(agentId)) return
    clearError(agentId)
    agentClient
      .killAgent(agentId)
      .catch(e => {
        console.error('[kill]', e)
        if (answerLost(agentId, 'kill', e, 'agent.killMayFinish')) return
        setError(agentId, { key: 'agent.killFailed', err: String(e), cause: causeOf(e) })
      })
      .finally(() => endInFlight(agentId))
  }

  // Cancel reservation (delete) — remove the reserved profile from the daemon (agentClient.deleteProfile); no other UI can delete a stale reserved profile.
  const cancelReserved = (agentId: string) => {
    if (!beginInFlight(agentId)) return
    clearError(agentId)
    agentClient
      .deleteProfile(agentId)
      .then(() => refreshProfiles())
      .catch(e => {
        console.error('[deleteProfile]', e)
        if (answerLost(agentId, 'deleteProfile', e, 'agent.cancelReservedMayFinish')) return
        setError(agentId, { key: 'agent.cancelReservedFailed', err: String(e), cause: causeOf(e) })
      })
      .finally(() => endInFlight(agentId))
  }

  // ★Drag reparent (ADR-0072 §5 — human drag and LLM calls share reparentProfile)★: react-arborist onMove gives dropParentId (null=root). No optimistic update — ReparentProfile → ProfileListUpdated redraws the forest. An invalid move (cycle/self/2-level/nonexistent parent)
  //   is rejected by the backend with Error → the tree keeps the old layout + inline error. A sync guard blocks duplicate fires from rapid clicks.
  const reparent = (childId: string, parentId: string | null) => {
    const node = flatRows.find(r => r.id === childId)
    const currentParentId = forest.find(root => root.children.some(c => c.id === childId))?.id ?? null
    if (!node || currentParentId === parentId) return
    if (!beginInFlight(childId)) return
    clearError(childId)
    agentClient
      .reparentProfile(childId, parentId)
      .then(() => refreshProfiles())
      .catch(e => {
        console.error('[reparentProfile]', e)
        if (answerLost(childId, 'reparentProfile', e, 'agent.reparentMayFinish')) return
        setError(childId, { key: 'agent.reparentFailed', err: String(e), cause: causeOf(e) })
      })
      .finally(() => endInFlight(childId))
  }

  // Starting a rename seeds the draft and `draftStart` with the shown name. The row menu is closed by the caller.
  const beginEdit = (node: AgentTreeNode) => {
    const name = treeDisplayName(node)
    setEditingId(node.id)
    setDraft(name)
    setDraftStart(name)
  }
  const cancelEdit = () => setEditingId(null)
  // ★Idempotent★: if editingId is not this row, return at once — stops Enter from re-firing commitEdit via unmount→blur (same as TabBar). Sync duplicate-fire blocking is beginInFlight(busyRef).
  // ★refreshProfiles() on success — symmetric with spawnProfile/deleteProfile★: the display name normally arrives via RenameProfile → ProfileListUpdated (no optimistic update), but a missed broadcast (reconnect window, lost event) would leave only this window stale;
  //   activateReserved/cancelReserved already re-pull the authoritative list on success. A normal broadcast re-applies the same full list — harmless and idempotent.
  const commitEdit = (node: AgentTreeNode) => {
    if (editingId !== node.id) return
    const trimmed = draft.trim()
    setEditingId(null)
    if (trimmed.length === 0 || trimmed === draftStart) return
    if (!beginInFlight(node.id)) return
    clearError(node.id)
    agentClient
      .renameProfile(node.id, trimmed)
      .then(() => refreshProfiles())
      .catch(e => {
        console.error('[renameProfile]', e)
        if (answerLost(node.id, 'renameProfile', e, 'agent.renameMayFinish')) return
        setError(node.id, { key: 'agent.renameFailed', err: String(e), cause: causeOf(e) })
      })
      .finally(() => endInFlight(node.id))
  }

  const openRowMenu = (node: AgentTreeNode, at: ContextMenuPlace) => {
    setSelectedAgent(node.id)
    setRowMenu({ at, agentId: node.id, kind: node.kind })
  }
  const menuNode = rowMenu ? flatRows.find(r => r.id === rowMenu.agentId) : undefined
  type RowMenuItem = { id: string; label: string; disabled: boolean; action: () => void }
  // PRD OD6 order: Presets… · Show in reference graph · Duplicate — both row kinds. "Presets…" is left out for an agent whose
  //   backend takes no preset (OD9 — the summary row says so; no row yet = offered); "Presets…" and "Duplicate" for a running agent
  //   with no profile (an ad-hoc start — neither has a profile to act on).
  const presetItems = (agentId: string): RowMenuItem[] => {
    const hasProfile = menuNode?.hasProfile ?? false
    const busy = busyIds.has(agentId)
    return [
      ...(hasProfile && rosterSummary.get(agentId)?.takes_presets !== false
        ? [{ id: 'presets', label: t('agentTree.presets'), disabled: busy, action: () => openPresets(agentId) }]
        : []),
      { id: 'showInGraph', label: t('agentTree.showInGraph'), disabled: busy, action: () => showInGraph(agentId) },
      ...(hasProfile ? [{ id: 'duplicate', label: t('agentTree.duplicate'), disabled: busy, action: () => duplicate(agentId) }] : []),
    ]
  }
  // ADR-0373: `id` is the React key — a label is translated text and must not be one.
  const rowMenuItems: RowMenuItem[] = !rowMenu
    ? []
    : rowMenu.kind === 'reserved'
      ? [
          {
            id: 'activate',
            label: t('agent.rowActivate'),
            disabled: busyIds.has(rowMenu.agentId),
            action: () => activateReserved(rowMenu.agentId),
          },
          ...presetItems(rowMenu.agentId),
          {
            id: 'rename',
            label: t('agent.rowRename'),
            disabled: busyIds.has(rowMenu.agentId) || !menuNode,
            action: () => menuNode && beginEdit(menuNode),
          },
          {
            id: 'cancelReserved',
            label: t('agent.rowCancelReserved'),
            disabled: busyIds.has(rowMenu.agentId),
            action: () => cancelReserved(rowMenu.agentId),
          },
        ]
      : [
          { id: 'open', label: t('agent.rowOpen'), disabled: busyIds.has(rowMenu.agentId), action: () => openInFocusedSlot(rowMenu.agentId) },
          {
            id: 'kill',
            label: t('agent.rowKill'),
            disabled: busyIds.has(rowMenu.agentId),
            action: () => killAgentGuarded(rowMenu.agentId),
          },
          ...presetItems(rowMenu.agentId),
          // ad-hoc (running without a profile) also opens the item, but if the backend says no-profile it shows the Error inline (not fabricated).
          {
            id: 'rename',
            label: t('agent.rowRename'),
            disabled: busyIds.has(rowMenu.agentId) || !menuNode,
            action: () => menuNode && beginEdit(menuNode),
          },
          // ★Coming soon (no backend command)★: protocolClient has no dedicated restart command (only kill→re-spawn). Do not fabricate — wire it when a real command exists (ADR-0011).
          { id: 'restart', label: t('agent.rowRestart'), disabled: true, action: () => {} },
        ]

  const rowContext: AgentRowContextValue = {
    selectedAgentId,
    busyIds,
    errorById,
    activationRejectedIds,
    launchCueById,
    rosterSummary,
    idPrefix,
    editingId,
    draft,
    setDraft,
    inputRef,
    setSelectedAgent,
    activateReserved,
    commitEdit,
    cancelEdit,
    openRowMenu,
  }

  return (
    // ★Structure = label (fixed) outside + only the tree in the area below★ (same as AgentMonitoringPicker, ADR-0053): the label is a flex sibling outside the scroll so it stays fixed. react-arborist (react-window) owns its virtualized scroll,
    //   so it is not wrapped in ScrollArea (scroll-ownership conflict). ★Pane-background marker = this outer flex container (data-agent-list)★: a pane-background right-click bubbles to the parent unified slot menu (ADR-0064); only a row right-click is stopPropagation'd by the row handler.
    <div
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
      <div ref={treeContainerRef} style={{ flex: 1, minHeight: 0, overflow: 'hidden' }}>
        {!listLoaded ? null : flatRows.length === 0 ? (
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
              // Attached to the focused row's rectangle (under it, or above it clear of it); at the tree's top when that row is scrolled
              //   out of the drawn window. The Menu key's contextmenu should land in the menu, which swallows it (`ContextMenu.tsx`) —
              //   read from Chromium's code (sent on keyup) and the menu taking the focus as soon as it is shown; unverified in
              //   WebView2 (QA, live).
              const rowEl = rowElementOf(focused.id)
              if (rowEl) {
                const { left, top, right, bottom } = rowEl.getBoundingClientRect()
                openRowMenu(focused.data, { rect: { left, top, right, bottom } })
              } else {
                const box = e.currentTarget.getBoundingClientRect()
                openRowMenu(focused.data, { x: box.left, y: box.top })
              }
              e.preventDefault()
              e.stopPropagation()
            }}
          >
            <AgentRowContext.Provider value={rowContext}>
              <RowDescriptionContext.Provider value={agentId => (agentId in errorById ? `${idPrefix}-error-${agentId}` : undefined)}>
                <Tree<AgentTreeNode>
                  ref={treeRef}
                  data={forest}
                  idAccessor="id"
                  childrenAccessor="children"
                  width={dimensions.width}
                  height={dimensions.height}
                  rowHeight={ROW_HEIGHT}
                  indent={INDENT}
                  openByDefault
                  // ★rename is our own right-click→inline input★: our draft state replaces react-arborist's built-in edit (onRename), so the built-in is off (no duplicate edit UI); multi-select is not needed → single select kept.
                  disableEdit
                  disableMultiSelection
                  renderRow={AgentTreeRow}
                  // ★Not draggable = a node without a profile (ADR-0072 drop guard)★: ad-hoc (SpawnByCwd) has no profile to reparent and the backend rejects no-profile with Error — block the drag up front (reserved and running-with-profile are draggable).
                  disableDrag={(data: AgentTreeNode) => !data.hasProfile}
                  // ★One-level cap + has-profile + parent-invariant UI guard (ADR-0072)★ — three things blocked in the UI:
                  //   ① a drop onto a non-root parent (= under a child), or dropping a node that already has children under another node (both make two levels). A leaf also has children:[], so react-arborist sees it as isInternal and the center drop applies.
                  //   ② a drop with a profile-less node (ad-hoc) as parent — nothing can attach there.
                  //   ③ a drop onto the same parent as now (including root↔root reorder) — backend ordering is created_at based, so reorder is unsupported; react-arborist shows same-parent reorder as a valid drop but nothing happens, so disable it (onMove is already a no-op).
                  //   ★Root-drop normalization★: on a root drop canDrop gives parentNode as the internal root pseudo-node (isRoot, level=-1, data={id:ROOT_ID}), not null; so ② and ③ apply only to a real parent (not isRoot), and root-target comparison is judged by dropParentId (root=null).
                  disableDrop={({ parentNode, dragNodes }) => {
                    const isRootDrop = parentNode == null || parentNode.isRoot
                    const dropParentId = isRootDrop ? null : parentNode.id
                    const dragParent = dragNodes[0]?.parent
                    const currentParentId = dragParent && !dragParent.isRoot ? dragParent.id : null
                    return (
                      (!isRootDrop && parentNode.level > 0) ||
                      (!isRootDrop && !parentNode.data.hasProfile) ||
                      dragNodes.some(n => Array.isArray(n.data.children) && n.data.children.length > 0) ||
                      currentParentId === dropParentId
                    )
                  }}
                  // ★Drag reparent = onMove (§5)★. Fires reparentProfile with dropParentId (null=root) (no optimistic update).
                  onMove={({ dragIds, parentId }) => {
                    // single drag assumed via disableMultiSelection — only [0] handled (revisit this line if multi-select is re-enabled).
                    if (dragIds.length !== 1) return
                    const childId = dragIds[0]
                    if (childId) reparent(childId, parentId)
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
          items={rowMenuItems.map((item): ContextMenuItem => ({ id: item.id, label: item.label, disabled: item.disabled, onSelect: item.action }))}
          markerPrefix="agent-row-menu"
          onClose={() => setRowMenu(null)}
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
 * with a failure is described by its full line, which the row itself cuts, so the keyboard reaches it.
 */
function AgentTreeRow({ node, attrs, innerRef, children }: RowRendererProps<AgentTreeNode>) {
  const describedBy = useContext(RowDescriptionContext)(node.id)
  const { 'aria-expanded': expanded, ...rest } = attrs
  return (
    <div
      {...rest}
      aria-expanded={node.data.children.length > 0 ? expanded : undefined}
      aria-describedby={describedBy}
      ref={innerRef}
      onFocus={e => e.stopPropagation()}
      onClick={node.handleClick}
    >
      {children}
    </div>
  )
}
