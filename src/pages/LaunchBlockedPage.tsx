// The launch-block window's page (PRD SD28 · G13): the blocked agent's preset editor in its
//   no-card mode — the same problem list as the launch check (agent-level rows included), a row press only selects, a double-click
//   goes to the item through the shell's find-and-focus (`libraryView.reveal` without a number), edits apply at once. Closed with ×
//   or Esc only, through the shell (`close_launch_blocked` — the window is frameless and holds no window-close permission); a press
//   outside, a lost focus or the library opening leave it open.
// Picked in `main.tsx` before the app root, so it runs none of the tab windows' boot: no command bridge (the shell must not count it
//   as a window that answers webview commands), no keybindings, no event bus. It boots only what the editor reads through — the
//   daemon link (`attachDaemonAtBoot`, attach only — ADR-0442) and the library read cache with its re-fetch causes (ADR-0426).
// The agent = the shell's view of this window (`launch_blocked_view`, answered for the calling window only), replaced when the shell
//   reuses the window for a newer request (`launch-blocked:updated`) — the editor then reads again. The view's rows (the refused
//   launch's reasons, `launch.*` lines from code + args — `blockReasonText`) show until both of the editor's reads have answered
//   after the view's revision arrived, and stay beside its read error when one fails — a slow or absent daemon, or a refresh after
//   a reuse, never leaves only a heading or the reads of the earlier request.
// The window's keys never start on <body>: the page's root holds the focus from the first paint until the editor shows, then the
//   editor's root takes it.

import { useCallback, useEffect, useLayoutEffect, useRef, useState, type RefObject } from 'react'
import { invoke } from '@tauri-apps/api/core'
import { listen } from '@tauri-apps/api/event'
import { getCurrentWindow } from '@tauri-apps/api/window'
import { X } from 'lucide-react'

import type { BlockView } from '../../src-tauri/bindings/BlockView'
import type { ProblemRow } from '../api/busTypes'
import { attachDaemonAtBoot } from '../api/clientFactory'
import PresetEditor from '../components/preset/PresetEditor'
import { PROBLEM_LIST_MAX_HEIGHT } from '../components/preset/ProblemList'
import { IconButton } from '../components/ui/Button'
import { t } from '../i18n'
import { useLanguage } from '../i18n/react'
import { blockReasonText } from '../lib/launchText'
import {
  invalidateLibrary,
  LibraryQueryProvider,
  useAgentLaunchBlocks,
  useAgentPresetsView,
  type DatedQuery,
} from '../slots/library/libraryQueries'
import { useLibraryTriggers } from '../slots/library/useLibraryTriggers'
import { reportFirstPaint } from '../theme/firstPaint'
import { installUiSettings } from '../theme/uiSettings'

/** The hash route the shell opens a block window on (`BLOCK_WINDOW_URL` in `src-tauri/src/launch_block.rs`). */
export const LAUNCH_BLOCKED_ROUTE = '#/launch-blocked'

const EVT_BLOCK_VIEW = 'launch-blocked:updated'
const CMD_VIEW = 'launch_blocked_view'
const CMD_CLOSE = 'close_launch_blocked'

// The editor's problem list cuts a line at the window's width, and in this narrow window that hides the reason, which stands last.
/** Lets the lines of `ProblemList` below it wrap (its `p` / `button` under `data-problem-list`). */
const WHOLE_REASONS = '[&_[data-problem-list]_:is(p,button)]:whitespace-normal [&_[data-problem-list]_:is(p,button)]:wrap-anywhere'

/** A row `blockReasonText` can read — the daemon's rows are outside data; anything else shows as the unknown-code line. */
function rowOf(value: unknown): ProblemRow {
  const code = (value as { code?: unknown } | null)?.code
  return typeof code === 'string' ? (value as ProblemRow) : ({ kind: 'broken', code: '?' } as ProblemRow)
}

function close(): void {
  invoke<void>(CMD_CLOSE).catch((e) => console.warn('[launchBlocked] close failed:', e))
}

export default function LaunchBlockedPage() {
  useLanguage()
  const rootRef = useRef<HTMLDivElement>(null)
  const [view, setView] = useState<BlockView | null>(null)
  // When the shown view arrived (`Date.now()` ms) — the editor's reads count from there (`useAnsweredSince`).
  const [viewAt, setViewAt] = useState(0)
  const [failed, setFailed] = useState(false)
  const [attached, setAttached] = useState(false)

  useEffect(() => installUiSettings(), [])

  // The window is shown focused with nothing in it holding the focus — before the editor shows (the link not yet tried, or the
  //   view unread) the root holds it. A layout effect, as `BlockedAgent`'s: no focus-entry trigger is registered yet to see it.
  const painted = view !== null || failed
  useLayoutEffect(() => {
    const active = document.activeElement
    if (painted && (active === null || active === document.body)) rootRef.current?.focus()
  }, [painted])

  // The editor's reads wait for the link to be tried, as the tab windows' boot pulls do — a read sent before it would fail.
  useEffect(() => {
    let disposed = false
    void attachDaemonAtBoot().then(() => {
      if (!disposed) setAttached(true)
    })
    return () => {
      disposed = true
    }
  }, [])

  // The highest revision shown — a late read or two pushes sent in reverse order never paint an older view.
  const shown = useRef(-1)

  useEffect(() => {
    let disposed = false
    let unlisten: (() => void) | undefined
    const apply = (next: BlockView) => {
      if (disposed || next.revision <= shown.current) return
      // A newer request for this window (a reuse): the editor's reads may predate what made it.
      if (shown.current >= 0) void invalidateLibrary()
      shown.current = next.revision
      setViewAt(Date.now())
      setView(next)
    }
    void (async () => {
      try {
        // ★Do not drop `target`★: `listen()` defaults to `Any`, and Tauri wakes `Any` listeners for every `emit_to`
        //   (`match_any_or_filter`) — another agent's block window would replace the agent here. The label comes from Tauri.
        const stop = await listen<BlockView>(EVT_BLOCK_VIEW, (e) => apply(e.payload), {
          target: getCurrentWindow().label,
        })
        if (disposed) {
          stop()
          return
        }
        unlisten = stop
      } catch (e) {
        console.warn('[launchBlocked] listen failed:', e)
      }
      // Read after the listener is registered, so no push falls between the two; `apply` drops it if a push was newer.
      try {
        apply(await invoke<BlockView>(CMD_VIEW))
      } catch (e) {
        console.warn('[launchBlocked] view read failed:', e)
        if (!disposed) setFailed(true)
      }
    })()
    return () => {
      disposed = true
      unlisten?.()
    }
  }, [])

  // The shell shows this window at its first paint — after the agent (or the failure line) is committed.
  useEffect(() => {
    if (view !== null || failed) reportFirstPaint(null)
  }, [view, failed])

  // An Esc a control inside uses (a menu, a search popover, a typed folder, a dialog) stops there and closes only that control.
  const onKey = useCallback((e: KeyboardEvent) => {
    if (e.key === 'Escape') close()
  }, [])
  useEffect(() => {
    window.addEventListener('keydown', onKey)
    return () => window.removeEventListener('keydown', onKey)
  }, [onKey])

  // Colours are theme variables only (`styles/theme.css`): this page runs outside the app root, so nothing above it sets the text
  //   colour — without it the text is the UA's black on the theme's dark background.
  return (
    <LibraryQueryProvider>
      <div
        ref={rootRef}
        className={`launch-blocked ${WHOLE_REASONS}`}
        tabIndex={-1}
        style={{
          outline: 'none',
          display: 'flex',
          flexDirection: 'column',
          height: '100vh',
          padding: 12,
          gap: 8,
          color: 'var(--text)',
          fontFamily: 'var(--font-ui)',
          fontSize: '12px',
        }}
      >
        <div style={{ display: 'flex', alignItems: 'center', gap: 8 }}>
          <h1 style={{ fontSize: 16, fontWeight: 600, margin: 0, flex: 1 }}>{t('launchBlocked.title')}</h1>
          <IconButton small label={t('launchBlocked.close')} onClick={close}>
            <X aria-hidden />
          </IconButton>
        </div>
        {failed && view === null && <div role="alert">{t('launchBlocked.readFailed')}</div>}
        {view !== null && !attached && <ShellReasons reasons={view.reasons} />}
        {view !== null && attached && (
          <BlockedAgent
            key={view.agent_id}
            agentId={view.agent_id}
            since={viewAt}
            reasons={view.reasons}
            rootRef={rootRef}
          />
        )}
      </div>
    </LibraryQueryProvider>
  )
}

/**
 * The agent's editor with the library re-fetch causes the agent preset slot also holds (window focus, link back, changes). Of the
 * Presets area's edits only the block window's fixes are on (PRD G13): × detaches, [Relink] replaces a preset that is not found —
 * no "+", "⇐" or ⋮⋮. The working folder stays editable, as in the agent preset slot.
 */
function BlockedAgent({
  agentId,
  since,
  reasons,
  rootRef,
}: {
  agentId: string
  /** When the shown view arrived (`Date.now()` ms). */
  since: number
  reasons: BlockView['reasons']
  rootRef: RefObject<HTMLDivElement | null>
}) {
  // The editor's root takes the focus when nothing in the window holds it — the page's root only stands in until the editor shows.
  //   A layout effect, so it runs before `useLibraryTriggers` registers its focus-entry trigger (a passive effect) — this first
  //   focus is no person's focus entry and re-reads nothing.
  useLayoutEffect(() => {
    const active = document.activeElement
    if (active === null || active === document.body || active === rootRef.current)
      rootRef.current?.querySelector<HTMLElement>('[data-agent-target]')?.focus()
  }, [rootRef])
  useLibraryTriggers(rootRef)
  const answered = useAnsweredSince(agentId, since)
  return (
    <div style={{ flex: 1, minHeight: 0, display: 'flex', flexDirection: 'column', gap: 8 }}>
      {answered ? null : <ShellReasons reasons={reasons} />}
      {/* The window is the host: a press on its empty space clears the selected row (PRD L186). */}
      <div style={{ flex: 1, minHeight: 0 }}>
        <PresetEditor target={{ kind: 'agent', agentId }} noCard hostRef={rootRef} agentEdits={{ detach: true, relink: true }} />
      </div>
    </div>
  )
}

/**
 * Whether both of the editor's reads (`agent.presets` · `agent.launchBlocks`, the same cache entries it draws from) have answered
 * at `since` or later with no read of them running — an answer of an earlier view does not count. Once true it stays true for that
 * `since` (a later re-fetch does not bring the shell's rows back).
 * A reuse invalidates the cache before the newer view is drawn, so a read in flight then runs on, and gets one more read after it
 * (`invalidateLibrary`): no read is idle until one sent for the newer view has answered.
 */
function useAnsweredSince(agentId: string, since: number): boolean {
  const view = useAgentPresetsView(agentId)
  const blocks = useAgentLaunchBlocks(agentId)
  const fresh = (read: DatedQuery<unknown>) =>
    !read.isFetching && read.error === null && read.data !== undefined && read.dataUpdatedAt >= since
  const answered = fresh(view) && fresh(blocks)
  const [confirmed, setConfirmed] = useState<number | null>(null)
  useEffect(() => {
    if (answered) setConfirmed(since)
  }, [answered, since])
  return answered || confirmed === since
}

/** The refused launch's reasons as the shell kept them — each a `launch.*` line made from its code + args, never the daemon's text. */
function ShellReasons({ reasons }: { reasons: BlockView['reasons'] }) {
  if (reasons.length === 0) return null
  return (
    // The problem list's cap: past it the lines scroll, so the editor below keeps its room in the fixed-size window.
    <ul
      data-launch-blocked-reasons=""
      style={{ margin: 0, paddingLeft: 18, flexShrink: 0, maxHeight: PROBLEM_LIST_MAX_HEIGHT, overflowY: 'auto' }}
    >
      {reasons.map((reason, i) => (
        <li key={i}>{blockReasonText(rowOf(reason))}</li>
      ))}
    </ul>
  )
}
