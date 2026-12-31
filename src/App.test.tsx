// App boot wiring — a tab window runs the global wiring (settings · keys · bus command report · scroll · daemon attach · list query).

import { act, cleanup, render, screen, waitFor } from '@testing-library/react'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'

const wiring = vi.hoisted(() => ({
  installUiSettings: vi.fn(() => () => {}),
  installKeybindings: vi.fn(() => () => {}),
  installZoomWheel: vi.fn(() => () => {}),
  installViewCommandBridge: vi.fn(() => () => {}),
  installNativeScrollActivity: vi.fn(() => () => {}),
  attachDaemonAtBoot: vi.fn(async () => {}),
  waitForTransportInit: vi.fn(async () => {}),
  initEventBus: vi.fn(async () => {}),
  getAgents: vi.fn(async () => []),
  listProfiles: vi.fn(async () => []),
  installPhoneLink: vi.fn(() => () => {}),
  installNetworkCheck: vi.fn(() => () => {}),
}))

vi.mock('./theme/uiSettings', () => ({ installUiSettings: wiring.installUiSettings }))
vi.mock('./commands/keybindings', () => ({ installKeybindings: wiring.installKeybindings, commandOfKey: () => null }))
vi.mock('./commands/zoomWheel', () => ({ installZoomWheel: wiring.installZoomWheel }))
vi.mock('./commands/viewCommandBridge', () => ({ installViewCommandBridge: wiring.installViewCommandBridge }))
vi.mock('./components/ui/nativeScrollActivity', () => ({
  installNativeScrollActivity: wiring.installNativeScrollActivity,
}))
vi.mock('./api/clientFactory', () => ({
  attachDaemonAtBoot: wiring.attachDaemonAtBoot,
  waitForTransportInit: wiring.waitForTransportInit,
  agentClient: { getAgents: wiring.getAgents, listProfiles: wiring.listProfiles },
}))
vi.mock('./store/phoneLinkStore', () => ({ installPhoneLink: wiring.installPhoneLink }))
vi.mock('./store/networkCheck', () => ({ installNetworkCheck: wiring.installNetworkCheck }))
vi.mock('./store/eventBus', () => ({ initEventBus: wiring.initEventBus }))
vi.mock('./commands/contributions', () => ({}))
// The layout stand-in renders a table string and has no language subscription of its own — only `App` re-renders it.
vi.mock('./components/layout/AppLayout', async () => {
  const { t } = await import('./i18n')
  return { default: () => <div data-testid="app-layout">{t('tab.create')}</div> }
})
vi.mock('./pages/PopoutPage', () => ({ default: () => <div data-testid="popout-page" /> }))

import App from './App'
import { setLanguage } from './i18n'
import { useZoomPercentStore } from './store/zoomPercentStore'

const origHash = window.location.hash

beforeEach(() => {
  for (const fn of Object.values(wiring)) fn.mockClear()
})

afterEach(() => {
  cleanup()
  window.location.hash = origHash
})

describe('App — boot wiring', () => {
  it('a tab window path (#/) runs the global wiring', async () => {
    window.location.hash = '#/'
    render(<App />)
    expect(screen.getByTestId('app-layout')).toBeTruthy()
    await waitFor(() => expect(wiring.getAgents).toHaveBeenCalled())
    // `installPhoneLink` and `installNetworkCheck` are a phone's.
    const { installPhoneLink, installNetworkCheck, ...everywhere } = wiring
    for (const [name, fn] of Object.entries(everywhere)) expect(fn, name).toHaveBeenCalled()
    expect(installPhoneLink).not.toHaveBeenCalled()
    expect(installNetworkCheck).not.toHaveBeenCalled()
  })

  // Its first try of a PC that is off ends after 20 s, and its tabs come from the bus.
  it('a phone shows its tabs without waiting for its PC, and reads its own side of the link', async () => {
    document.documentElement.dataset.device = 'phone'
    window.location.hash = '#/'
    wiring.attachDaemonAtBoot.mockReturnValueOnce(new Promise(() => {}))
    try {
      render(<App />)
      await waitFor(() => expect(wiring.initEventBus).toHaveBeenCalled())
      expect(wiring.installPhoneLink).toHaveBeenCalled()
      expect(wiring.installNetworkCheck).toHaveBeenCalled()
      // Its window cannot be zoomed.
      expect(wiring.installZoomWheel).not.toHaveBeenCalled()
    } finally {
      delete document.documentElement.dataset.device
    }
  })

  it('the bus starts once the transport is up, and the agents and profiles are read only after the attach', async () => {
    window.location.hash = '#/'
    let transportUp = () => {}
    let attached = () => {}
    wiring.waitForTransportInit.mockReturnValueOnce(new Promise<void>(resolve => (transportUp = resolve)))
    wiring.attachDaemonAtBoot.mockReturnValueOnce(new Promise<void>(resolve => (attached = resolve)))
    render(<App />)
    await act(async () => {})
    expect(wiring.attachDaemonAtBoot).toHaveBeenCalled()
    expect(wiring.initEventBus).not.toHaveBeenCalled()
    await act(async () => transportUp())
    expect(wiring.initEventBus).toHaveBeenCalledTimes(1)
    expect(wiring.getAgents).not.toHaveBeenCalled()
    expect(wiring.listProfiles).not.toHaveBeenCalled()
    await act(async () => attached())
    expect(wiring.getAgents).toHaveBeenCalledTimes(1)
    expect(wiring.listProfiles).toHaveBeenCalledTimes(1)
  })
})

// ADR-0589
it.each(['#/', '#/popup'])('a window at %s shows the zoom box', async hash => {
  window.location.hash = hash
  render(<App />)
  act(() => useZoomPercentStore.getState().show())
  expect(await screen.findByText('100%')).toBeTruthy()
  act(() => useZoomPercentStore.getState().hide())
})

// ADR-0373: a language switch re-renders the tree from `App`.
describe('App — language switch', () => {
  afterEach(() => {
    act(() => {
      setLanguage('en')
    })
  })

  it('text below App follows setLanguage without a remount', async () => {
    window.location.hash = '#/'
    render(<App />)
    const layout = screen.getByTestId('app-layout')
    expect(layout.textContent).toBe('New tab')

    act(() => {
      setLanguage('ko')
    })

    expect(screen.getByTestId('app-layout')).toBe(layout)
    expect(layout.textContent).toBe('새 탭') // hangul-ok
    await waitFor(() => expect(wiring.getAgents).toHaveBeenCalled())
  })
})
