// The launch-block window's page — a placeholder until the real block window: the agent's name and its block reasons, each a
//   `launch.*` line made from the daemon's code + args (`blockReasonText` — never the daemon's English text), closed with × or Esc
//   through the shell (`close_launch_blocked` — the window is frameless and holds no window-close permission).
// Picked in `main.tsx` before the app root, so this window runs none of the tab windows' boot (daemon attach, command bridge,
//   keybindings) — the shell must not count it as a window that answers webview commands.
// Content = the shell's view of this window (`launch_blocked_view`, answered for the calling window only), replaced when the shell
//   reuses the window for a newer request (`launch-blocked:updated`).

import { useCallback, useEffect, useRef, useState } from 'react'
import { invoke } from '@tauri-apps/api/core'
import { listen } from '@tauri-apps/api/event'
import { getCurrentWindow } from '@tauri-apps/api/window'

import type { BlockView } from '../../src-tauri/bindings/BlockView'
import type { ProblemRow } from '../api/busTypes'
import { t } from '../i18n'
import { useLanguage } from '../i18n/react'
import { blockReasonText, escapeControls } from '../lib/launchText'
import { reportFirstPaint } from '../theme/firstPaint'
import { installUiSettings } from '../theme/uiSettings'

/** The hash route the shell opens a block window on (`BLOCK_WINDOW_URL` in `src-tauri/src/launch_block.rs`). */
export const LAUNCH_BLOCKED_ROUTE = '#/launch-blocked'

const EVT_BLOCK_VIEW = 'launch-blocked:updated'
const CMD_VIEW = 'launch_blocked_view'
const CMD_CLOSE = 'close_launch_blocked'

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
  const [view, setView] = useState<BlockView | null>(null)
  const [failed, setFailed] = useState(false)

  useEffect(() => installUiSettings(), [])

  // The highest revision shown — a late read or two pushes sent in reverse order never paint an older view.
  const shown = useRef(-1)

  useEffect(() => {
    let disposed = false
    let unlisten: (() => void) | undefined
    const apply = (next: BlockView) => {
      if (disposed || next.revision <= shown.current) return
      shown.current = next.revision
      setView(next)
    }
    void (async () => {
      try {
        // ★Do not drop `target`★: `listen()` defaults to `Any`, and Tauri wakes `Any` listeners for every `emit_to`
        //   (`match_any_or_filter`) — another agent's block window would paint its reasons here. The label comes from Tauri.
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

  // The shell shows this window at its first paint — after the content (or the failure line) is committed.
  useEffect(() => {
    if (view !== null || failed) reportFirstPaint(null)
  }, [view, failed])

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
    <div
      className="launch-blocked"
      style={{ display: 'flex', flexDirection: 'column', height: '100vh', padding: 12, gap: 8, color: 'var(--text)' }}
    >
      <div style={{ display: 'flex', alignItems: 'center', gap: 8 }}>
        <h1 style={{ fontSize: 14, margin: 0, flex: 1 }}>{t('launchBlocked.title')}</h1>
        <button
          type="button"
          aria-label={t('launchBlocked.close')}
          title={t('launchBlocked.close')}
          onClick={close}
          style={{ color: 'var(--text)' }}
        >
          ×
        </button>
      </div>
      {view !== null && (
        <div data-testid="launch-blocked-agent" style={{ color: 'var(--text-muted)' }}>
          {escapeControls(view.agent_name)}
        </div>
      )}
      {failed && view === null && <div role="alert">{t('launchBlocked.readFailed')}</div>}
      {view !== null && view.reasons.length === 0 && <div>{t('launchBlocked.none')}</div>}
      {view !== null && view.reasons.length > 0 && (
        <ul style={{ margin: 0, paddingLeft: 18, overflow: 'auto' }}>
          {view.reasons.map((reason, i) => (
            <li key={i}>{blockReasonText(rowOf(reason))}</li>
          ))}
        </ul>
      )}
    </div>
  )
}
