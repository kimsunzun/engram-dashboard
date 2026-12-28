// ADR-0557: what the page tells a phone's shell about a start, and that it tells a PC's shell nothing.
import { act, cleanup, fireEvent, render, screen, waitFor } from '@testing-library/react'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'

import type { ViewSnapshot } from '../api/layoutTypes'

const invokeMock = vi.hoisted(() => vi.fn())
vi.mock('@tauri-apps/api/core', () => ({
  invoke: (cmd: string, args?: unknown) => invokeMock(cmd, args) as Promise<unknown>,
  Channel: class {
    onmessage: unknown = null
  },
}))
vi.mock('@tauri-apps/api/event', () => ({ listen: vi.fn(async () => () => {}) }))
vi.mock('@tauri-apps/api/window', () => ({ getCurrentWindow: () => ({ label: 'main' }) }))
vi.mock('@tauri-apps/api/app', () => ({ getIdentifier: async () => 'com.engram.test' }))
vi.mock('../theme/firstPaint', () => ({ reportFirstPaint: vi.fn() }))
vi.mock('../components/layout/ViewLayoutRenderer', () => ({ default: () => <div data-testid="view-renderer" /> }))

import WindowLayout from '../components/layout/WindowLayout'
import { RootErrorBoundary } from '../components/ui/RootErrorBoundary'
import { t } from '../i18n'
import { useViewStore } from '../store/viewStore'

/** What the shell was told, in order. */
const reports = () =>
  invokeMock.mock.calls.filter(c => c[0] === 'report_start').map(c => (c[1] as { shows: string }).shows)

function snapshot(viewId: string): ViewSnapshot {
  return {
    view_id: viewId,
    layout: { type: 'slot', id: `s-${viewId}`, content: { type: 'empty' } },
    focused_slot_id: `s-${viewId}`,
    expanded: false,
    foreign_slots: [],
    slot_spatial: [],
    slot_rects: [],
    split_rects: [],
    ratio_min: 0.1,
    ratio_max: 0.9,
    slot_generations: [],
    version: 1,
  }
}

/** The shell's answers; a command in `fails` is refused. */
function shell(fails: readonly string[] = []) {
  invokeMock.mockImplementation(async (cmd: string, args?: unknown) => {
    if (fails.includes(cmd)) throw new Error(`${cmd} refused`)
    if (cmd === 'window_role') return { role: 'model', generation: null }
    if (cmd === 'list_tabs') {
      return { label: 'main', window_id: 'main', tabs: [{ id: 'v1', name: 'Tab 1', named: true, expanded: false }], active: 'v1', version: 1 }
    }
    if (cmd === 'get_view') return snapshot((args as { viewId: string }).viewId)
    return undefined
  })
}

/** Past every retry of the page's pulls (about a second), in steps: a pull that waits for a render starts only after an `act` ends. Fake timers only. */
async function passRetries() {
  for (let step = 0; step < 4; step++) {
    await act(async () => {
      await vi.advanceTimersByTimeAsync(2_000)
    })
  }
}

let consoleError: ReturnType<typeof vi.spyOn>

beforeEach(() => {
  document.documentElement.dataset.device = 'phone'
  invokeMock.mockReset()
  useViewStore.setState({ layouts: {}, windows: {}, renderModeOverride: {} })
  consoleError = vi.spyOn(console, 'error').mockImplementation(() => {})
  vi.spyOn(console, 'warn').mockImplementation(() => {})
})

afterEach(() => {
  cleanup()
  vi.restoreAllMocks()
  vi.useRealTimers()
  delete document.documentElement.dataset.device
})

describe('what a phone is told about a start', () => {
  it('the tabs, once the visible one has its layout', async () => {
    let answer: (view: ViewSnapshot) => void = () => {}
    shell()
    const answers = invokeMock.getMockImplementation()!
    invokeMock.mockImplementation((cmd: string, args?: unknown) =>
      cmd === 'get_view'
        ? new Promise<ViewSnapshot>(resolve => {
            answer = resolve
          })
        : (answers(cmd, args) as Promise<unknown>),
    )
    render(<WindowLayout label="main" />)
    await waitFor(() => expect(invokeMock.mock.calls.some(c => c[0] === 'get_view')).toBe(true))
    expect(reports()).toEqual([])

    await act(async () => answer(snapshot('v1')))
    await waitFor(() => expect(reports()).toEqual(['tabs']))
  })

  it.each([['list_tabs'], ['get_view']])('the tabs did not load when %s is refused for good', async cmd => {
    vi.useFakeTimers()
    shell([cmd])
    render(<WindowLayout label="main" />)
    await passRetries()
    expect(reports()).toEqual(['tabs_not_loaded'])
  })

  it('the error page, and nothing about its redraw from the boundary itself', async () => {
    shell()
    let throws = true
    function Page() {
      if (throws) throw new Error('boom')
      return <div data-testid="page" />
    }
    render(
      <RootErrorBoundary>
        <Page />
      </RootErrorBoundary>,
    )
    await waitFor(() => expect(reports()).toEqual(['error_page']))
    expect(consoleError).toHaveBeenCalled()

    throws = false
    fireEvent.click(screen.getByRole('button', { name: t('window.redraw') }))
    expect(screen.getByTestId('page')).toBeTruthy()
    expect(reports()).toEqual(['error_page'])
  })

  it('a report waits for the one before it, and a refused one does not hold the next', async () => {
    const { reportStart } = await import('./startReport')
    let refuse: (e: Error) => void = () => {}
    invokeMock.mockImplementationOnce(
      () =>
        new Promise((_, reject) => {
          refuse = reject
        }),
    )
    reportStart('tabs')
    reportStart('error_page')
    await waitFor(() => expect(reports()).toEqual(['tabs']))

    refuse(new Error('gone'))
    await waitFor(() => expect(reports()).toEqual(['tabs', 'error_page']))
  })
})

describe('on a PC, whose shell has no such invoke', () => {
  it('neither the tabs, a failed load nor the error page is reported', async () => {
    delete document.documentElement.dataset.device
    vi.useFakeTimers()
    shell()
    render(<WindowLayout label="main" />)
    await passRetries()
    expect(screen.getByTestId('view-renderer')).toBeTruthy()
    cleanup()

    useViewStore.setState({ layouts: {}, windows: {} })
    shell(['list_tabs'])
    render(<WindowLayout label="main" />)
    await passRetries()
    expect(screen.getByTestId('window-boot-error')).toBeTruthy()

    const Broken = () => {
      throw new Error('boom')
    }
    render(
      <RootErrorBoundary>
        <Broken />
      </RootErrorBoundary>,
    )
    expect(screen.getByRole('alert')).toBeTruthy()
    await passRetries()

    expect(reports()).toEqual([])
  })
})
