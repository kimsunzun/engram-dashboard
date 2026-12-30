import { act, cleanup, fireEvent, render, screen } from '@testing-library/react'
import { afterEach, beforeEach, expect, it, vi } from 'vitest'

const daemon = vi.hoisted(() => ({ attach: vi.fn(async () => {}), busCommand: vi.fn(async (_name: string): Promise<unknown> => ({})) }))
vi.mock('../api/clientFactory', () => ({
  agentClient: {
    busCommand: (name: string) => daemon.busCommand(name),
    connectionState: 'connected',
    onConnectionStateChange: () => () => {},
    onLibraryChanged: () => () => {},
    onAgentListUpdated: () => () => {},
    onProfileListUpdated: () => () => {},
  },
  attachDaemonAtBoot: () => daemon.attach(),
}))
const shell = vi.hoisted(() => ({ invoke: vi.fn(async (_cmd: string, _args?: unknown): Promise<unknown> => undefined) }))
vi.mock('@tauri-apps/api/core', () => ({ invoke: (cmd: string, args?: unknown) => shell.invoke(cmd, args) }))
vi.mock('@tauri-apps/api/event', () => ({ listen: async () => () => {} }))
vi.mock('@tauri-apps/api/window', () => ({ getCurrentWindow: () => ({ label: 'light-0a1b2c3d-1' }) }))
vi.mock('../theme/uiSettings', () => ({ installUiSettings: () => () => {} }))
const firstPaint = vi.hoisted(() => vi.fn())
vi.mock('../theme/firstPaint', () => ({ reportFirstPaint: (g: number | null) => firstPaint(g) }))

import { node, sampleReply } from '../slots/reference-graph/testing/graphFixtures'
import LightWindowPage from './LightWindowPage'

class FakeObserver {
  observe() {}
  unobserve() {}
  disconnect() {}
}

const shellCalls = (cmd: string) => shell.invoke.mock.calls.filter(([c]) => c === cmd).map(([, args]) => args)
const graph = () => screen.queryByRole('region', { name: 'Reference graph' })
const nodeEl = (id: string) =>
  [...document.querySelectorAll<HTMLElement>('.react-flow__node')].find(el => el.dataset.id === id) ?? null
let viewer: () => Promise<unknown>

beforeEach(() => {
  vi.stubGlobal('ResizeObserver', FakeObserver)
  vi.stubGlobal('IntersectionObserver', FakeObserver)
  // React Flow reads the viewport transform through DOMMatrixReadOnly, which jsdom lacks.
  vi.stubGlobal(
    'DOMMatrixReadOnly',
    class {
      m22 = 1
      constructor(_t?: string) {}
    },
  )
  daemon.busCommand.mockReset()
  daemon.busCommand.mockImplementation(async () => {
    const reply = sampleReply()
    return { ...reply, nodes: [...reply.nodes, node('lib/gone.md', 'Missing')] }
  })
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
  vi.unstubAllGlobals()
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
  expect(graph()).not.toBeNull()
  await vi.waitFor(() => expect(shellCalls('reference_graph_take')).toMatchObject([{ viewer: 'viewer-7' }]))
  expect(document.activeElement).not.toBe(document.body)
})

it('says so when the shell names no viewer for it', async () => {
  vi.spyOn(console, 'warn').mockImplementation(() => {})
  viewer = () => Promise.reject('not the graph window')
  render(<LightWindowPage />)
  await vi.waitFor(() => expect(screen.getByRole('alert').textContent).toBe('Could not read what this window shows.'))
  expect(graph()).toBeNull()
})

async function openGraph() {
  render(<LightWindowPage />)
  await vi.waitFor(() => expect(nodeEl('lib/CLAUDE.md')).not.toBeNull())
}

it('Esc in the search clears the text and leaves the window open; only the next one closes it', async () => {
  await openGraph()
  const field = screen.getByRole<HTMLInputElement>('searchbox')
  field.focus()
  fireEvent.change(field, { target: { value: 'claude' } })
  fireEvent.keyDown(field, { key: 'Escape', isComposing: true })
  expect(field.value).toBe('claude')
  expect(fireEvent.keyDown(field, { key: 'Escape' })).toBe(false)
  expect(field.value).toBe('')
  expect(document.activeElement).toBe(field)
  expect(shellCalls('close_light_window')).toEqual([])
  fireEvent.keyDown(field, { key: 'Escape' })
  expect(shellCalls('close_light_window')).toHaveLength(1)
})

it("Esc on a node's menu closes the menu, not the window", async () => {
  await openGraph()
  fireEvent.contextMenu(nodeEl('lib/CLAUDE.md')!)
  await vi.waitFor(() => expect(document.activeElement?.getAttribute('role')).toBe('menu'))
  fireEvent.keyDown(document.activeElement!, { key: 'Escape' })
  expect(screen.queryByRole('menu')).toBeNull()
  expect(shellCalls('close_light_window')).toEqual([])
})

it('a right-click on the empty canvas or on a node with no location brings up nothing, not the browser’s menu either', async () => {
  await openGraph()
  for (const el of [document.querySelector('.react-flow__pane')!, nodeEl('lib/gone.md')!]) {
    expect(fireEvent.contextMenu(el)).toBe(false)
    expect(screen.queryByRole('menu')).toBeNull()
  }
  expect(fireEvent.contextMenu(screen.getByRole('searchbox'))).toBe(true)
})
