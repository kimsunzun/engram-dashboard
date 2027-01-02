import { useEffect } from 'react'
import { HashRouter, Routes, Route } from 'react-router-dom'
import { installUiSettings } from './theme/uiSettings'
import AppLayout from './components/layout/AppLayout'
import PopoutPage from './pages/PopoutPage'
import { initEventBus } from './store/eventBus'
import { agentClient, attachDaemonAtBoot, waitForTransportInit } from './api/clientFactory'
import { isPhone } from './device/phone'
import { installNetworkCheck } from './store/networkCheck'
import { installPhoneLink } from './store/phoneLinkStore'
import { retryAsync } from './util/retryInvoke'
import { useAgentStore } from './store/agentStore'
// ADR-0055/0064: a single import of the command + slot menu contribution registration manifest — at boot every register(...)·
//   registerSlotMenu(...) runs and fills the registry and the slot menu contributions (scattered imports unified, ADR-0064 §4).
import './commands/contributions'
import { installKeybindings } from './commands/keybindings'
// ADR-0155: tells the shell about this window's commands and passes the envelopes the shell sends down into the same registry (TRD §6 Step 4).
import { installAgentRowAnswers } from './commands/agentLinks'
import { findAgentRow } from './commands/agentTreeCommands'
import { installViewCommandBridge } from './commands/viewCommandBridge'
// ADR-0053: applies the same scrollbar visibility rule as the seam to native scrollers outside the seam (ScrollArea) (= the xterm viewport).
//   It is style wiring, so it is installed once at the app root, not in the slot components (this wiring comes up in every tab window).
import { installNativeScrollActivity } from './components/ui/nativeScrollActivity'
import { RootErrorBoundary } from './components/ui/RootErrorBoundary'
// ADR-0491: the bottom-right popup column, once per window (this root renders the main and the pop-out windows alike); importing
//   the launch-notice popup registers it as a column item.
import { BottomRightColumn } from './components/ui/BottomRightColumn'
import { ZoomPercent } from './components/layout/ZoomPercent'
import DraftQuestionHost from './components/preset/DraftQuestionHost'
import './components/launch/LaunchNoticePopup'
import { useLanguage } from './i18n/react'

function bootPull<T>(name: string, fetch: () => Promise<T>, apply: (value: T) => void): void {
  retryAsync(fetch, {
    onRetry: (err, attempt) => {
      console.warn(`[App] retrying ${name} #${attempt}:`, err)
    },
  })
    .then(apply)
    .catch(err => console.warn(`[App] ${name} finally failed:`, err))
}

function App() {
  // ADR-0373: a language change re-renders the whole tree from here (no remount — component state stays). A `memo` boundary
  //   below that renders `t()` text reads the language itself.
  useLanguage()

  // The theme is decided by the shell — the window theme (`window.setTheme`) ?? the shell setting `theme.default` (ADR-0265). Until the boot query
  // comes back, the theme the shell stamped on the window when creating it shows (`theme/bootTheme.ts`).
  // ★Only the value is swapped — no remount (ADR-0149)★.
  useEffect(() => installUiSettings(), [])

  // ADR-0055: the returned disposer keeps listeners from piling up on unmount/HMR.
  useEffect(() => installKeybindings(), [])

  // ★The `contributions` import above has already run and the registry is filled★ (module side effects are evaluated before
  //   this component) — so the list reported here is not empty. The same disposer discipline.
  useEffect(() => installViewCommandBridge(), [])

  useEffect(() => (isPhone() ? undefined : installAgentRowAnswers(findAgentRow)), [])

  // ADR-0053: see the import comment above. The same disposer discipline (prevents HMR duplicates).
  useEffect(() => installNativeScrollActivity(), [])

  useEffect(() => (isPhone() ? installPhoneLink() : undefined), [])
  useEffect(() => (isPhone() ? installNetworkCheck() : undefined), [])

  useEffect(() => {
    // ADR-0442: a window's boot only attaches — the app process starts the daemon at launch (setting `daemon.startOnLaunch`), and no
    // window starts it on its own (a window that did revived a daemon the user had stopped).
    void (async () => {
      const attached = attachDaemonAtBoot()
      // The bus does not wait for the attach: it alone hears the shell's layout changes, and a first try can be long (20 s on a phone whose PC is off).
      await waitForTransportInit()
      void initEventBus()
      // The pulls below wait for it, to find the link already tried. What they miss comes with the first connection (`eventBus` resync).
      await attached
      // ADR-0102: the boot pull is wrapped in retries.
      // Right after the daemon connects, IPC can be momentarily not ready, so a one-shot failure would turn straight into a blank.
      // ★Profiles are retried too★: the tree stays empty until it receives the first list (AgentList), so a single failure means a stuck empty area.
      bootPull('getAgents', () => agentClient.getAgents(), agents => useAgentStore.getState().setAgents(agents))
      // ADR-0018: needed for the tree to draw reserved (empty-shell) nodes.
      bootPull('listProfiles', () => agentClient.listProfiles(), p => useAgentStore.getState().setProfiles(p))
    })()
  }, [])

  // The boundary sits inside this component and outside the router — wrapping this component would make 「Redraw」 remount it and rerun the boot effect
  //   above (daemon attach · list · profile queries). Only the routed screen needs redrawing.
  return (
    <RootErrorBoundary>
      <HashRouter>
        <div style={{ height: '100vh' }}>
          <Routes>
            <Route path="/" element={<AppLayout />} />
            {/* Runtime windows (popout · new empty window) — windows with tabs at ?window=<label> (ADR-0057). */}
            <Route path="/popup" element={<PopoutPage />} />
          </Routes>
        </div>
      </HashRouter>
      <BottomRightColumn />
      <ZoomPercent />
      {/* ADR-0338 decision 10: the close question of a tab, slot or pop-out showing an unsaved preset draft — once per window. */}
      <DraftQuestionHost />
    </RootErrorBoundary>
  )
}

export default App
