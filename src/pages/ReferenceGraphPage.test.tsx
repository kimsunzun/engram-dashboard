import { act, cleanup, render, screen } from '@testing-library/react'
import { afterEach, beforeEach, expect, it, vi } from 'vitest'

const daemon = vi.hoisted(() => ({ attach: vi.fn(async () => {}) }))
vi.mock('../api/clientFactory', () => ({
  agentClient: {
    connectionState: 'connected',
    onConnectionStateChange: () => () => {},
    onLibraryChanged: () => () => {},
    onAgentListUpdated: () => () => {},
    onProfileListUpdated: () => () => {},
  },
  attachDaemonAtBoot: () => daemon.attach(),
}))
const shell = vi.hoisted(() => ({ invoke: vi.fn(async (_cmd: string): Promise<unknown> => undefined) }))
vi.mock('@tauri-apps/api/core', () => ({ invoke: (cmd: string) => shell.invoke(cmd) }))
vi.mock('@tauri-apps/api/event', () => ({ listen: async () => () => {} }))
vi.mock('@tauri-apps/api/window', () => ({ getCurrentWindow: () => ({ label: 'light-0a1b2c3d-1' }) }))
vi.mock('../theme/uiSettings', () => ({ installUiSettings: () => () => {} }))
const firstPaint = vi.hoisted(() => vi.fn())
vi.mock('../theme/firstPaint', () => ({ reportFirstPaint: (g: number | null) => firstPaint(g) }))
// The viewer itself is `ReferenceGraphSlot.test.tsx`'s.
vi.mock('../slots/reference-graph/ReferenceGraphSlot', () => ({
  default: ({ viewerId }: { viewerId: string }) => <div data-testid="graph" data-viewer={viewerId} />,
}))

import LightWindowPage from './LightWindowPage'

const graph = () => screen.queryByTestId('graph')
let viewer: () => Promise<unknown>

beforeEach(() => {
  daemon.attach.mockReset()
  daemon.attach.mockImplementation(async () => {})
  firstPaint.mockReset()
  viewer = async () => 'viewer-7'
  shell.invoke.mockReset()
  shell.invoke.mockImplementation(async cmd => {
    if (cmd === 'light_window_view') return { key: { kind: 'reference-graph' }, name: '', closing: null }
    if (cmd === 'reference_graph_window_viewer') return viewer()
    return undefined
  })
})

afterEach(() => {
  cleanup()
  vi.restoreAllMocks()
})

it('has its title and first paint before the link is tried, then the graph under the viewer id of this window (ADR-0591)', async () => {
  let attached: () => void = () => {}
  daemon.attach.mockImplementation(() => new Promise<void>(resolve => (attached = resolve)))
  render(<LightWindowPage />)
  await vi.waitFor(() => expect(screen.getByRole('heading', { level: 1 }).textContent).toBe('Reference graph'))
  await act(async () => {})
  expect(firstPaint).toHaveBeenCalledWith(null)
  expect(graph()).toBeNull()
  await act(async () => attached())
  expect(graph()?.dataset.viewer).toBe('viewer-7')
  expect(document.activeElement).not.toBe(document.body)
})

it('says so when the shell names no viewer for it', async () => {
  vi.spyOn(console, 'warn').mockImplementation(() => {})
  viewer = () => Promise.reject('not the graph window')
  render(<LightWindowPage />)
  await vi.waitFor(() => expect(screen.getByRole('alert').textContent).toBe('Could not read what this window shows.'))
  expect(graph()).toBeNull()
})
