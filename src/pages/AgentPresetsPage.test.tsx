import { act, cleanup, fireEvent, render, screen, within } from '@testing-library/react'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'

const daemon = vi.hoisted(() => ({
  busCommand: vi.fn(async (_name: string, _args: unknown): Promise<unknown> => ({})),
  answers: new Map<string, unknown>(),
  attach: vi.fn(async () => {}),
  agentsChanged: [] as (() => void)[],
}))
vi.mock('../api/clientFactory', () => ({
  agentClient: {
    busCommand: (name: string, args: unknown) => daemon.busCommand(name, args),
    connectionState: 'connected',
    onConnectionStateChange: () => () => {},
    onLibraryChanged: () => () => {},
    onAgentListUpdated: (cb: () => void) => {
      daemon.agentsChanged.push(cb)
      return () => daemon.agentsChanged.splice(daemon.agentsChanged.indexOf(cb), 1)
    },
    onProfileListUpdated: () => () => {},
  },
  attachDaemonAtBoot: () => daemon.attach(),
}))
const LABEL = 'light-0a1b2c3d-1'
const shell = vi.hoisted(() => ({
  invoke: vi.fn(async (_cmd: string, _args?: unknown): Promise<unknown> => undefined),
  listeners: [] as { event: string; handler: (e: { payload: unknown }) => void }[],
}))
vi.mock('@tauri-apps/api/core', () => ({ invoke: (cmd: string, args?: unknown) => shell.invoke(cmd, args) }))
vi.mock('@tauri-apps/api/event', () => ({
  listen: async (event: string, handler: (e: { payload: unknown }) => void) => {
    const entry = { event, handler }
    shell.listeners.push(entry)
    return () => shell.listeners.splice(shell.listeners.indexOf(entry), 1)
  },
}))
vi.mock('@tauri-apps/api/window', () => ({ getCurrentWindow: () => ({ label: LABEL }) }))
vi.mock('../theme/uiSettings', () => ({ installUiSettings: () => () => {} }))
const firstPaint = vi.hoisted(() => vi.fn())
vi.mock('../theme/firstPaint', () => ({ reportFirstPaint: (g: number | null) => firstPaint(g) }))

globalThis.IntersectionObserver = class {
  observe() {}
  disconnect() {}
} as unknown as typeof IntersectionObserver

import type { AgentPresetsOk, PresetGetOk } from '../api/busTypes'
import { __resetRegistryForTest } from '../commands/registry'
import { SEARCH_DELAY_MS } from '../components/preset/SearchList'
import { resetAgentPresetsCollapseForTest } from '../slots/agent-presets/agentPresetsCollapse'
import { clearLibraryQueriesForTest } from '../slots/library/libraryQueries'
import { resetLibraryViewStoreForTest } from '../slots/library/libraryViewStore'
import LightWindowPage from './LightWindowPage'

const AGENT = 'bbbbbbbb-0000-4000-8000-000000000002'
const A = 'team/a.yaml'
const B = 'team/b.yaml'

const agentView = (over: Partial<AgentPresetsOk> = {}): AgentPresetsOk => ({
  agent_id: AGENT,
  name: 'reviewer',
  default_preset: true,
  presets: [A, B],
  cwd: 'D:/work',
  workspace_lock: null,
  harness: 'claude',
  mode: 'StreamJson',
  base_rev: 'rev-1',
  takes_presets: true,
  folders: [],
  conflicts: [],
  problems: [],
  notices: [],
  ...over,
})
const preset = (path: string): PresetGetOk => ({
  path,
  rev: 'r1',
  presets: [],
  instructions: [],
  skills: [],
  hooks: [],
  settings: [],
  folders: [],
  conflicts: [],
  problems: [],
  notices: [],
  agents: 1,
})

let lightView: unknown
const shellCalls = (cmd: string) => shell.invoke.mock.calls.filter(([c]) => c === cmd).map(([, args]) => args)
const title = () => screen.getByRole('heading', { level: 1 }).textContent
const editor = () => document.querySelector<HTMLElement>('[data-agent-target]')
const row = (name: string) => screen.getByRole('listitem', { name })

async function advance(ms = 0) {
  await act(async () => {
    await vi.advanceTimersByTimeAsync(ms)
  })
}
async function mount() {
  render(<LightWindowPage />)
  await advance()
  await advance()
}

beforeEach(() => {
  vi.useFakeTimers({ toFake: ['setTimeout', 'clearTimeout'] })
  __resetRegistryForTest()
  resetLibraryViewStoreForTest()
  Element.prototype.scrollIntoView = vi.fn()
  lightView = { key: { kind: 'agent-presets', agent: AGENT }, name: 'reviewer', closing: null, activated: true }
  firstPaint.mockReset()
  daemon.attach.mockReset()
  daemon.attach.mockImplementation(async () => {})
  daemon.agentsChanged.length = 0
  daemon.answers.clear()
  daemon.answers.set('agent.presets', agentView())
  daemon.answers.set('agent.launchBlocks', { agent_id: AGENT, name: 'reviewer', reasons: [] })
  daemon.answers.set('library.status', { daemon_id: 'd', mounts: [], config: '', suggested_new: '', root_generation: 7 })
  daemon.answers.set('library.list', { rows: [], folders: [], unavailable: [] })
  for (const path of [A, B, 'built-in/presets/default.yaml']) daemon.answers.set(`preset.get ${path}`, preset(path))
  daemon.busCommand.mockReset()
  daemon.busCommand.mockImplementation(async (name, args) => {
    const key = [`${name} ${(args as { path?: string }).path}`, name].find(k => daemon.answers.has(k))
    if (key === undefined) throw new Error(`unexpected ${name}`)
    return daemon.answers.get(key)
  })
  shell.listeners.length = 0
  shell.invoke.mockReset()
  shell.invoke.mockImplementation(async cmd => {
    if (cmd === 'light_window_view') return lightView
    if (cmd === 'view_states') {
      return {
        revision: 1,
        libraries: [],
        library_collapse: {},
        agent_presets: { working_folder: false, presets: false },
        selection: { revision: 1, libraries: [{ number: 1, paths: ['team/c.yaml'], kinds: ['preset'], stamp: 1 }] },
      }
    }
    return undefined
  })
})

afterEach(() => {
  cleanup()
  clearLibraryQueriesForTest()
  resetAgentPresetsCollapseForTest()
  vi.restoreAllMocks()
  vi.useRealTimers()
})

describe('AgentPresetsPage (ADR-0591)', () => {
  it('has its title and its first paint before the link is tried, then the editor, which takes the focus and is read once', async () => {
    let attached: () => void = () => {}
    daemon.attach.mockImplementation(() => new Promise<void>(resolve => (attached = resolve)))
    await mount()
    expect(title()).toBe('Presets - reviewer')
    expect(screen.getByTestId('compact-title-icon').classList).toContain('lucide-layers')
    expect(firstPaint).toHaveBeenCalledWith(null)
    expect(editor()).toBeNull()
    expect(daemon.busCommand).not.toHaveBeenCalled()
    await act(async () => attached())
    await advance()
    expect(editor()?.dataset.agentTarget).toBe(AGENT)
    expect(document.activeElement).toBe(editor())
    expect(daemon.busCommand.mock.calls.filter(([name]) => name === 'agent.presets')).toEqual([['agent.presets', { target: AGENT }]])
  })

  // ADR-0599: the first row stands before the shell has said what the window is; nothing that is told by then may be lost with it.
  it('dims its title row when an LLM opened the window without the focus, and not when the focus came before the view was read', async () => {
    const dimmed = () => screen.getByTestId('light-title-row').dataset.windowActive === 'false'
    lightView = { ...(lightView as object), activated: false }
    await mount()
    expect(dimmed()).toBe(true)
    cleanup()

    let read: (view: unknown) => void = () => {}
    const plain = shell.invoke.getMockImplementation()!
    shell.invoke.mockImplementation((cmd, args) => (cmd === 'light_window_view' ? new Promise(resolve => (read = resolve)) : plain(cmd, args)))
    await mount()
    expect(screen.getByRole('heading', { level: 1 }).textContent).toBe('Engram')
    act(() => shell.listeners.filter(l => l.event === 'tauri://focus').forEach(l => l.handler({ payload: null })))
    await act(async () => read(lightView))
    await advance()
    expect(title()).toBe('Presets - reviewer')
    expect(dimmed()).toBe(false)
  })

  it('names an agent the shell does not know as its tab does, and follows a rename (a re-fetch cause of the preset slot)', async () => {
    lightView = { key: { kind: 'agent-presets', agent: AGENT }, name: '', closing: null, activated: true }
    let attached: () => void = () => {}
    daemon.attach.mockImplementation(() => new Promise<void>(resolve => (attached = resolve)))
    await mount()
    expect(title()).toBe('Presets - Agent')
    await act(async () => attached())
    await advance()
    expect(title()).toBe('Presets - reviewer')
    daemon.answers.set('agent.presets', agentView({ name: 'critic' }))
    act(() => daemon.agentsChanged.forEach(cb => cb()))
    await advance()
    expect(title()).toBe('Presets - critic')
  })

  it('has every edit of the preset slot — add, ⇐, detach, reorder, relink — and opens no card', async () => {
    const gone = 'team/gone.yaml'
    daemon.answers.set(
      'agent.presets',
      agentView({ presets: [A, B, gone], problems: [{ kind: 'missing', item: gone, via: [], code: 'not-found', args: {} }] }),
    )
    await mount()
    expect(screen.getByRole('button', { name: 'Add to Presets' })).toBeTruthy()
    expect(screen.getByRole('button', { name: 'Add selected preset' })).toBeTruthy()
    expect(within(row('a.yaml')).getByRole('button', { name: 'Remove a.yaml' })).toBeTruthy()
    expect(document.querySelectorAll('[data-reorder-index]').length).toBeGreaterThan(0)
    expect(within(row('gone.yaml')).getByRole('button', { name: 'Relink gone.yaml' })).toBeTruthy()
    fireEvent.click(row('a.yaml'))
    await advance()
    expect(row('a.yaml').hasAttribute('data-selected')).toBe(true)
    expect(document.querySelector('[data-detail-card]')).toBeNull()
  })

  // ADR-0591 decision 7: "+" is off in the launch-blocked window, so its wait is seen here.
  it.each([
    ['went in', [], true],
    ['was skipped', [{ item: 'team/c.yaml', code: 'not-found', args: {} }], false],
  ])('a close waits for a preset being added: it %s', async (_how, skipped, closed) => {
    vi.spyOn(HTMLElement.prototype, 'clientHeight', 'get').mockReturnValue(600)
    daemon.answers.set('library.list', {
      rows: [{ path: 'team/c.yaml', kind: 'Preset', name: 'c.yaml', references: 0, description: '' }],
      folders: [],
      unavailable: [],
    })
    await mount()
    let reply: (v: unknown) => void = () => {}
    const answered = daemon.busCommand.getMockImplementation()!
    daemon.busCommand.mockImplementation((name, args) =>
      name === 'agent.attachPreset' ? new Promise(resolve => (reply = resolve)) : answered(name, args),
    )
    fireEvent.click(screen.getByRole('button', { name: 'Add to Presets' }))
    const popover = screen.getByRole('dialog', { name: 'Search presets' })
    fireEvent.change(within(popover).getByRole('searchbox'), { target: { value: 'c' } })
    await advance(SEARCH_DELAY_MS)
    await advance()
    fireEvent.click(within(popover).getAllByRole('option').find(o => o.getAttribute('data-search-path') === 'team/c.yaml')!)
    await advance()
    act(() => shell.listeners.filter(l => l.event === 'light-window:close').forEach(l => l.handler({ payload: { ask: 1 } })))
    await advance()
    expect(shellCalls('settle_light_window_close')).toEqual([])
    await act(async () => reply({ applied: skipped.length === 0 ? ['team/c.yaml'] : [], skipped, view: agentView() }))
    await advance()
    expect(shellCalls('settle_light_window_close')).toEqual([{ ask: 1, close: closed }])
  })

  it('Esc closes the "+" popover first and the window after it', async () => {
    await mount()
    fireEvent.click(screen.getByRole('button', { name: 'Add to Presets' }))
    fireEvent.keyDown(document.activeElement!, { key: 'Escape' })
    expect(screen.queryByRole('dialog')).toBeNull()
    expect(shellCalls('close_light_window')).toEqual([])
    fireEvent.keyDown(document.activeElement!, { key: 'Escape' })
    expect(shellCalls('close_light_window')).toHaveLength(1)
  })
})
