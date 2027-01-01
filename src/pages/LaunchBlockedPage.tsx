// The launch-block window (PRD SD28 · G13), a kind of light window (`LightWindowPage.tsx`, which picks it and boots what it reads through): the blocked agent's preset
//   editor in its no-card mode — the same problem list as the launch check (agent-level rows included), a row press only selects, a double-click goes to the
//   item through the shell's find-and-focus (`libraryView.reveal` without a number), edits apply at once. How it closes = the frame and
//   `components/window/lightWindow.ts`.
// The agent = the shell's view of this window (`launch_blocked_view`, answered for the calling window only), replaced when the shell
//   reuses the window for a newer request (`launch-blocked:updated`) — the editor then reads again. The content is
//   `components/launch/BlockedAgent.tsx`.
// Its title is the presets window's and says nothing of the refusal: the reasons in the content do, and go as they are solved (user 2027-01-02).

import { useEffect, useRef, useState } from 'react'
import { invoke } from '@tauri-apps/api/core'
import { listen } from '@tauri-apps/api/event'
import { getCurrentWindow } from '@tauri-apps/api/window'

import type { BlockView } from '../../src-tauri/bindings/BlockView'
import { BlockedAgent, ShellReasons } from '../components/launch/BlockedAgent'
import { WHOLE_REASONS } from '../components/preset/ProblemList'
import LightWindowFrame from '../components/window/LightWindowFrame'
import { t } from '../i18n'
import { useLanguage } from '../i18n/react'
import { invalidateLibrary, useAgentPresetsView } from '../slots/library/libraryQueries'
import { reportFirstPaint } from '../theme/firstPaint'
import type { LightWindowKindProps } from './LightWindowPage'
import { presetsTitle } from './presetsTitle'

const EVT_BLOCK_VIEW = 'launch-blocked:updated'
const CMD_VIEW = 'launch_blocked_view'

export default function LaunchBlockedPage({ attached, name }: LightWindowKindProps) {
  useLanguage()
  const rootRef = useRef<HTMLDivElement>(null)
  const [view, setView] = useState<BlockView | null>(null)
  // When the shown view arrived (`Date.now()` ms) — the editor's reads count from there (`useAnsweredSince`).
  const [viewAt, setViewAt] = useState(0)
  const [failed, setFailed] = useState(false)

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

  // The editor's own read, whose name follows a rename; the shell's view keeps the one it was made with.
  const read = useAgentPresetsView(attached && view !== null ? view.agent_id : null).data

  // The shell shows this window at its first paint — after the agent (or the failure line) is committed.
  useEffect(() => {
    if (view !== null || failed) reportFirstPaint(null)
  }, [view, failed])

  return (
    <LightWindowFrame
      title={presetsTitle(read?.name ?? view?.agent_name ?? name)}
      contentRef={rootRef}
      className={`launch-blocked p-[12px] gap-[8px] ${WHOLE_REASONS}`}
    >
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
    </LightWindowFrame>
  )
}
