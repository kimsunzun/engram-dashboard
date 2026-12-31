// The launch-block window's page (PRD SD28 · G13): the blocked agent's preset editor in its
//   no-card mode — the same problem list as the launch check (agent-level rows included), a row press only selects, a double-click
//   goes to the item through the shell's find-and-focus (`libraryView.reveal` without a number), edits apply at once. Closed with ×
//   or Esc only, through the shell (`close_launch_blocked` — the window is frameless and holds no window-close permission); a press
//   outside, a lost focus or the library opening leave it open.
// Picked in `main.tsx` before the app root, so it runs none of the tab windows' boot: no command bridge (the shell must not count it
//   as a window that answers webview commands), no keybindings, no event bus. It boots only what the editor reads through — the
//   daemon link (`attachDaemonAtBoot`, attach only — ADR-0442) and the library read cache with its re-fetch causes (ADR-0426).
// The agent = the shell's view of this window (`launch_blocked_view`, answered for the calling window only), replaced when the shell
//   reuses the window for a newer request (`launch-blocked:updated`) — the editor then reads again. The content is
//   `components/launch/BlockedAgent.tsx`.
// The window's keys never start on <body>: the page's root holds the focus from the first paint until the editor shows, then the
//   editor's root takes it.

import { useCallback, useEffect, useLayoutEffect, useRef, useState } from 'react'
import { invoke } from '@tauri-apps/api/core'
import { listen } from '@tauri-apps/api/event'
import { getCurrentWindow } from '@tauri-apps/api/window'
import { X } from 'lucide-react'

import type { BlockView } from '../../src-tauri/bindings/BlockView'
import { attachDaemonAtBoot } from '../api/clientFactory'
import { BlockedAgent, ShellReasons, WHOLE_REASONS } from '../components/launch/BlockedAgent'
import { IconButton } from '../components/ui/Button'
import { installNativeScrollActivity } from '../components/ui/nativeScrollActivity'
import { t } from '../i18n'
import { useLanguage } from '../i18n/react'
import { invalidateLibrary, LibraryQueryProvider } from '../slots/library/libraryQueries'
import { reportFirstPaint } from '../theme/firstPaint'
import { installUiSettings } from '../theme/uiSettings'

/** The hash route the shell opens a block window on (`BLOCK_WINDOW_URL` in `src-tauri/src/launch_block.rs`). */
export const LAUNCH_BLOCKED_ROUTE = '#/launch-blocked'

const EVT_BLOCK_VIEW = 'launch-blocked:updated'
const CMD_VIEW = 'launch_blocked_view'
const CMD_CLOSE = 'close_launch_blocked'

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
  // ADR-0602: the editor's fields are a pane whose bar hides.
  useEffect(() => installNativeScrollActivity(), [])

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
