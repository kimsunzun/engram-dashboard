// The page of every light window (`src-tauri/src/light_window.rs`), built at runtime on this file's hash route and picked in `main.tsx` before the app root. It runs none of
//   the tab windows' boot: no command bridge (the shell must not count it as a window that answers webview commands), no keybindings, no event bus. It boots
//   what every kind reads through — the UI settings, the daemon link (`attachDaemonAtBoot`, attach only — ADR-0442) and the library read cache with its re-fetch
//   causes (ADR-0426) — and answers the shell's request to close (`components/window/lightWindow.ts`).
// Which kind it is comes from the shell for the calling window (`light_window_view`), never from the label or the URL. A kind draws `LightWindowFrame` with its title and its
//   content, and reports the first paint (`reportFirstPaint`) once it has something to show: the shell shows the window then.
// ADR-0591

import { useEffect, useRef, useState } from 'react'
import { invoke } from '@tauri-apps/api/core'
import { listen } from '@tauri-apps/api/event'
import { getCurrentWindow } from '@tauri-apps/api/window'

import type { CloseAsk } from '../../src-tauri/bindings/CloseAsk'
import type { LightWindowView } from '../../src-tauri/bindings/LightWindowView'
import { attachDaemonAtBoot } from '../api/clientFactory'
import { LightWindowContext, useLightWindowClose } from '../components/window/lightWindow'
import LightWindowFrame from '../components/window/LightWindowFrame'
import { useWindowFocused, WindowFocusedContext } from '../components/window/useWindowFocused'
import { t } from '../i18n'
import { useLanguage } from '../i18n/react'
import { LibraryQueryProvider } from '../slots/library/libraryQueries'
import { reportFirstPaint } from '../theme/firstPaint'
import { installUiSettings } from '../theme/uiSettings'
import AgentPresetsPage from './AgentPresetsPage'
import LaunchBlockedPage from './LaunchBlockedPage'

/** The hash route the shell opens a light window on (`LIGHT_WINDOW_URL`). */
export const LIGHT_WINDOW_ROUTE = '#/light-window'

const EVT_CLOSE = 'light-window:close'

export interface LightWindowKindProps {
  /** The daemon link was tried; a read sent before it would fail. */
  attached: boolean
  /** The agent's name as the shell knew it when the window opened, for the title until the kind's own read answers; empty = not known. */
  name: string
}

function kindOf({ key, name }: LightWindowView, attached: boolean) {
  const props = { attached, name }
  switch (key.kind) {
    case 'launch-blocked':
      return <LaunchBlockedPage {...props} />
    case 'agent-presets':
      return <AgentPresetsPage {...props} agentId={key.agent} />
  }
}

export default function LightWindowPage() {
  const [view, setView] = useState<LightWindowView | null>(null)
  const [failed, setFailed] = useState(false)
  const [attached, setAttached] = useState(false)
  const { light, answer } = useLightWindowClose()
  const focused = useWindowFocused(view?.activated)

  useEffect(() => installUiSettings(), [])

  useEffect(() => {
    let disposed = false
    void attachDaemonAtBoot().then(() => {
      if (!disposed) setAttached(true)
    })
    return () => {
      disposed = true
    }
  }, [])

  useEffect(() => {
    let disposed = false
    let unlisten: (() => void) | undefined
    void (async () => {
      try {
        // ★Do not drop `target`★: `listen()` defaults to `Any`, and Tauri wakes `Any` listeners for every `emit_to` (`match_any_or_filter`) — a close of
        //   another light window would close this one.
        const stop = await listen<CloseAsk>(EVT_CLOSE, e => answer(e.payload), { target: getCurrentWindow().label })
        if (disposed) {
          stop()
          return
        }
        unlisten = stop
      } catch (e) {
        console.warn('[lightWindow] listen failed:', e)
      }
      // Read after the listener is registered: a close asked before it stands in the answer.
      try {
        const view = await invoke<LightWindowView>('light_window_view')
        if (disposed) return
        setView(view)
        if (view.closing !== null) answer(view.closing)
      } catch (e) {
        console.warn('[lightWindow] view read failed:', e)
        if (!disposed) setFailed(true)
      }
    })()
    return () => {
      disposed = true
      unlisten?.()
    }
  }, [answer])

  return (
    <LightWindowContext value={light}>
      <WindowFocusedContext value={focused}>
        <LibraryQueryProvider>{view !== null ? kindOf(view, attached) : <NoKind failed={failed} />}</LibraryQueryProvider>
      </WindowFocusedContext>
    </LightWindowContext>
  )
}

/** Before the shell has said what the window is, and when it could not: the window can still be moved and closed. */
function NoKind({ failed }: { failed: boolean }) {
  useLanguage()
  const contentRef = useRef<HTMLDivElement>(null)
  useEffect(() => {
    if (failed) reportFirstPaint(null)
  }, [failed])
  return (
    <LightWindowFrame title="Engram" contentRef={contentRef} className="p-[12px]">
      {failed && <div role="alert">{t('lightWindow.readFailed')}</div>}
    </LightWindowFrame>
  )
}
