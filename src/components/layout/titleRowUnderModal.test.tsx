// ADR-0540 — a real window (main's AppLayout, a pop-out's PopoutPage, both with the real WindowLayout and title row) under an open modal:
// exactly the title row's drag spot and its window buttons stay usable, on every screen of the window. The whole tree is asserted.
// jsdom does not enforce `inert`, hit-test or drag a window — that a press on a tab head reaches the row and moves the window is checked in the app.

import { act, cleanup, fireEvent, render, screen, waitFor } from '@testing-library/react'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'

const { listeners, invokeMock, connection } = vi.hoisted(() => ({
  listeners: new Map<string, (e: { payload: unknown }) => void>(),
  invokeMock: vi.fn(async (_cmd: string, _args?: unknown): Promise<unknown> => undefined),
  connection: {
    connectionError: null,
    connectionBand: { kind: 'not_connected', refused: false },
    onConnectionStateChange: () => () => {},
  },
}))
vi.mock('@tauri-apps/api/event', () => ({
  listen: async (event: string, handler: (e: { payload: unknown }) => void) => {
    listeners.set(event, handler)
    return () => {}
  },
}))
vi.mock('@tauri-apps/api/core', () => ({
  invoke: (cmd: string, args?: unknown) => invokeMock(cmd, args),
  Channel: class {
    onmessage: unknown = null
  },
}))
vi.mock('@tauri-apps/api/window', () => ({ getCurrentWindow: () => ({ label: 'main' }) }))
vi.mock('@tauri-apps/api/app', () => ({ getIdentifier: async () => 'com.engram.test' }))
vi.mock('../../theme/firstPaint', () => ({ reportFirstPaint: () => {} }))
vi.mock('../../api/clientFactory', async importOriginal => ({
  ...(await importOriginal<typeof import('../../api/clientFactory')>()),
  agentClient: connection,
}))
vi.mock('./ViewLayoutRenderer', () => ({
  default: () => (
    <div data-testid="view-renderer">
      <input />
    </div>
  ),
}))

import '../../commands/tabCommands' // Registration of `window.*` that the buttons call (in production `commands/contributions.ts`)
import { fakeKeybindingsClient } from '../../api/testing/fakeKeybindingsClient'
import { createRestoreClient } from '../../api/restoreClient'
import { fakeRestoreIpc, view } from '../../api/testing/fakeRestoreIpc'
import { installKeybindings } from '../../commands/keybindings'
import PopoutPage from '../../pages/PopoutPage'
import { useViewStore } from '../../store/viewStore'
import { Modal } from '../ui/Modal'
import AppLayout from './AppLayout'
import { __resetMinSizeReportForTest } from './titleRow/minSizeReport'

const POPOUT = 'slot-popup-1'
const FRAME = {
  restored: { w: 1200, h: 800 },
  maximized: false,
  fullscreen: false,
  insets: { t: 0, r: 0, b: 0, l: 0 },
  focused: true,
  caption: { buttons: true, leading_inset: 0, snap_overlay: false },
  zoom: 1,
}
const origHash = window.location.hash
/** What `list_tabs` does: answers, never answers (loading screen), or fails (boot failure screen). */
let tabs: 'ready' | 'pending' | 'failing'

beforeEach(() => {
  tabs = 'ready'
  listeners.clear()
  __resetMinSizeReportForTest()
  useViewStore.setState({ layouts: {}, windows: {}, renderModeOverride: {} })
  vi.spyOn(console, 'warn').mockImplementation(() => {})
  vi.spyOn(console, 'error').mockImplementation(() => {})
  invokeMock.mockReset()
  invokeMock.mockImplementation(async (cmd, args) => {
    if (cmd === 'window_role') return { role: 'model', generation: null }
    if (cmd === 'window_control') return { deferred: false, pending: false, shown_all: false, focused: false, close: null }
    if (cmd === 'list_tabs') {
      if (tabs === 'pending') return new Promise(() => {})
      if (tabs === 'failing') throw new Error('backend down')
      const { window: label } = args as { window: string }
      return {
        label,
        window_id: `wid-${label}`,
        number: 1,
        tabs: [{ id: 'v1', name: 'Tab 1', named: true, expanded: false }, { id: 'v2', name: 'Tab 2', named: true, expanded: false }],
        active: 'v1',
        version: 1,
      }
    }
    return undefined
  })
})
afterEach(() => {
  cleanup()
  window.location.hash = origHash
  vi.restoreAllMocks()
})

const restoreIdle = () => createRestoreClient(fakeRestoreIpc(view('none', { saves: false })).ipc)

async function openWindow(which: 'main' | 'popout', screenId: string): Promise<void> {
  if (which === 'popout') window.location.hash = `#/popup?window=${POPOUT}`
  render(which === 'main' ? <AppLayout restore={restoreIdle()} /> : <PopoutPage />)
  await waitFor(() => expect(screen.getByTestId(screenId)).toBeTruthy(), { timeout: 3000 })
  await act(async () => {})
}

const openModal = () =>
  render(
    <Modal onBack="must-answer" testId="dialog" labelledBy="dialog-title">
      <h2 id="dialog-title">Question</h2>
      <input data-testid="dialog-field" />
    </Modal>,
  )

/** Every element of the body outside the dialog with no `inert` at or above it. */
const usable = () => {
  const dialog = screen.getByTestId('dialog')
  return [...document.body.querySelectorAll('*')].filter(el => el.closest('[inert]') === null && !dialog.contains(el))
}

/** What may be usable: the live parts with what is inside them, and the elements that only lead to them. */
function allowed(live: readonly string[]): Element[] {
  const row = screen.getByTestId('title-row')
  const path: Element[] = [row, screen.getByTestId('caption-buttons')]
  for (let el = row.parentElement; el !== null && el !== document.body; el = el.parentElement) path.push(el)
  const parts = live.map(id => screen.getByTestId(id)).flatMap(el => [el, ...el.querySelectorAll('*')])
  return [...document.body.querySelectorAll('*')].filter(el => path.includes(el) || parts.includes(el))
}

const MAIN_LIVE = ['title-grab-gap', 'caption-minimize', 'caption-maximize', 'caption-close']
const POPOUT_LIVE = ['title-grab-gap', 'caption-minimize', 'caption-maximize']

describe('a window under an open modal (ADR-0540)', () => {
  it.each([
    ['main', 'tab-bar', 'ready', MAIN_LIVE],
    ['main', 'window-loading', 'pending', MAIN_LIVE],
    ['main', 'window-boot-error', 'failing', MAIN_LIVE],
    ['popout', 'tab-bar', 'ready', POPOUT_LIVE],
    ['popout', 'window-loading', 'pending', POPOUT_LIVE],
    ['popout', 'window-boot-error', 'failing', POPOUT_LIVE],
  ] as const)('%s, screen %s: only the drag spot and the window buttons stay usable, and all of it comes back', async (which, screenId, state, live) => {
    tabs = state
    await openWindow(which, screenId)
    const modal = openModal()
    expect(usable()).toEqual(allowed(live))
    // The blocked parts by name — so an empty screen cannot pass for a blocked one.
    const blocked = [screenId, 'notice-overlay', ...(state === 'ready' ? ['tab-settings', 'window-number', 'tab-canvas'] : []), ...(which === 'popout' ? ['caption-close'] : [])]
    for (const id of blocked) for (const el of screen.getAllByTestId(id)) expect(el.closest('[inert]'), id).not.toBeNull()
    modal.unmount()
    expect(document.querySelectorAll('[inert]')).toHaveLength(0)
  })

  // ADR-0594 · ui-rules R15
  it('a pop-out with the compact row: only the drag spot stays usable; the title and ✕ are blocked', async () => {
    const plain = invokeMock.getMockImplementation()!
    invokeMock.mockImplementation(async (cmd, args) => {
      if (cmd === 'list_tabs') {
        return { ...((await plain(cmd, args)) as object), tabs: [{ id: 'v1', name: 'Reference graph', named: false, expanded: false }] }
      }
      if (cmd === 'get_view') {
        const layout = { type: 'slot', id: 's1', content: { type: 'reference_graph' } }
        return { view_id: 'v1', layout, focused_slot_id: 's1', expanded: false, foreign_slots: [], slot_spatial: [], slot_rects: [], split_rects: [], ratio_min: 0.1, ratio_max: 0.9, slot_generations: [], version: 1 }
      }
      return plain(cmd, args)
    })
    await openWindow('popout', 'tab-bar')
    await waitFor(() => expect(screen.queryByTestId('tab-add')).toBeNull())
    openModal()
    const blocked = (id: string) => screen.getByTestId(id).closest('[inert]') !== null
    expect(['title-row', 'title-grab-gap', 'tab-bar', 'caption-close'].map(blocked)).toEqual([false, false, true, true])
  })

  it('tabs that arrive while the modal is open are blocked, the row stays usable', async () => {
    let answer: (payload: unknown) => void = () => {}
    const plain = invokeMock.getMockImplementation()!
    invokeMock.mockImplementation(async (cmd, args) => (cmd === 'list_tabs' ? new Promise(res => (answer = res)) : plain(cmd, args)))
    await openWindow('main', 'window-loading')
    await waitFor(() => expect(invokeMock.mock.calls.some(c => c[0] === 'list_tabs')).toBe(true))
    openModal()
    await act(async () => answer(await plain('list_tabs', { window: 'main' })))
    await waitFor(() => expect(screen.getByTestId('tab-bar')).toBeTruthy())
    await act(async () => {})
    expect(usable()).toEqual(allowed(MAIN_LIVE))
  })

  it('the row itself is marked as a drag spot; its buttons run their commands and the focus stays in the dialog', async () => {
    await openWindow('main', 'tab-bar')
    openModal()
    expect(screen.getByTestId('title-row').getAttribute('data-tauri-drag-region')).toBe('')
    const field = screen.getByTestId('dialog-field')
    field.focus()
    for (const id of ['caption-minimize', 'caption-maximize', 'caption-close']) {
      expect(fireEvent.mouseDown(screen.getByTestId(id)), id).toBe(false)
      fireEvent.click(screen.getByTestId(id))
    }
    await waitFor(() =>
      expect(invokeMock.mock.calls.filter(c => c[0] === 'window_control').map(c => (c[1] as { action: string }).action)).toEqual([
        'minimize',
        'maximize',
        'close',
      ]),
    )
    expect(document.activeElement).toBe(field)
  })

  it('maximizing under the open modal keeps the height of the row and the overlay below it', async () => {
    await openWindow('main', 'tab-bar')
    openModal()
    const height = () => [screen.getByTestId('title-row').style.height, document.documentElement.style.getPropertyValue('--title-row-height')]
    expect(height()).toEqual(['40px', '40px'])
    act(() => listeners.get('window:frame')!({ payload: { ...FRAME, maximized: true } }))
    expect(height()).toEqual(['40px', '40px'])
    expect(screen.getByTestId('dialog').style.top).toBe('var(--title-row-height, 0px)')
    expect(usable()).toEqual(allowed(MAIN_LIVE))
  })
})

// ADR-0580: with the row hidden, F11 is the way back to a window that can be moved.
describe('full screen and an open modal', () => {
  const facts = (fullscreen: boolean) => act(() => listeners.get('window:frame')!({ payload: { ...FRAME, fullscreen } }))
  const row = () => [screen.getByTestId('title-row').style.display, document.documentElement.style.getPropertyValue('--title-row-height')]
  const asked = () => invokeMock.mock.calls.filter(c => c[0] === 'window_control').map(c => c[1])

  it.each([
    ['main', 'main', MAIN_LIVE],
    ['popout', POPOUT, POPOUT_LIVE],
  ] as const)('%s: F11 in the dialog asks the shell for this window; the dialog then starts at the top edge, and after F11 again the row is usable', async (which, label, live) => {
    const dispose = installKeybindings(fakeKeybindingsClient().client)
    try {
      await openWindow(which, 'tab-bar')
      facts(true)
      expect(row()).toEqual(['none', '0px'])
      openModal()
      const field = screen.getByTestId('dialog-field')
      field.focus()
      expect(fireEvent.keyDown(field, { key: 'F11', code: 'F11' })).toBe(false)
      await act(async () => {})
      expect(asked()).toEqual([{ window: label, action: 'toggle_full_screen', ifEmpty: null }])
      facts(false)
      expect(row()).toEqual(['flex', '40px'])
      expect(usable()).toEqual(allowed(live))
      expect(document.activeElement).toBe(field)
      facts(true)
      expect(row()).toEqual(['none', '0px'])
      expect(screen.getByTestId('dialog')).toBeTruthy()
    } finally {
      dispose()
      facts(false)
    }
  })

  it.each(['main', 'popout'] as const)('%s: a boot failure screen shows the row in full screen too', async which => {
    tabs = 'failing'
    await openWindow(which, 'window-boot-error')
    facts(true)
    expect(row()).toEqual(['flex', '40px'])
    expect(screen.getByTestId('caption-close')).toBeTruthy()
    facts(false)
  })
})

describe('the restore question', () => {
  it('leaves main the same usable parts as any other modal', async () => {
    render(<AppLayout restore={createRestoreClient(fakeRestoreIpc(view('awaiting')).ipc)} />)
    await waitFor(() => expect(screen.getByTestId('tab-bar')).toBeTruthy())
    const overlay = await screen.findByTestId('restore-overlay')
    await act(async () => {})
    const left = [...document.body.querySelectorAll('*')].filter(el => el.closest('[inert]') === null && !overlay.contains(el))
    expect(left).toEqual(allowed(MAIN_LIVE))
  })
})
