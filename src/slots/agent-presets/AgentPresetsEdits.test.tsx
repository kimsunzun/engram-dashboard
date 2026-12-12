import { act, cleanup, fireEvent, render, screen, within } from '@testing-library/react'
import { afterAll, afterEach, beforeAll, beforeEach, describe, expect, it, vi } from 'vitest'

const daemon = vi.hoisted(() => ({
  busCommand: vi.fn(async (_name: string, _args: unknown): Promise<unknown> => ({})),
  answers: new Map<string, unknown>(),
}))
vi.mock('../../api/clientFactory', () => ({
  agentClient: {
    busCommand: (name: string, args: unknown) => daemon.busCommand(name, args),
    connectionState: 'connected',
    onConnectionStateChange: () => () => {},
    onLibraryChanged: () => () => {},
    onAgentListUpdated: () => () => {},
    onProfileListUpdated: () => () => {},
  },
}))
const shell = vi.hoisted(() => ({
  invoke: vi.fn(async (_cmd: string, _args?: unknown): Promise<unknown> => undefined),
  selection: [] as [number, string[], string[]][],
}))
vi.mock('@tauri-apps/api/core', () => ({ invoke: (cmd: string, args?: unknown) => shell.invoke(cmd, args) }))
vi.mock('@tauri-apps/api/event', () => ({ listen: async () => () => {} }))
const settings = vi.hoisted(() => ({ hidden: '' as string | undefined, set: vi.fn(async (_key: string, _value: string) => ({})) }))
vi.mock('../../api/settingsClient', () => ({
  settingsClient: {
    get: (key: string) => (key === 'confirm.hidden' ? settings.hidden : undefined),
    set: (key: string, value: string) => settings.set(key, value),
  },
}))

globalThis.IntersectionObserver = class {
  observe() {}
  disconnect() {}
} as unknown as typeof IntersectionObserver

import { BusCommandError } from '../../api/agentClient'
import type { AgentPresetsOk, LibraryListOk, PresetGetOk, ProblemRow } from '../../api/busTypes'
import { __resetRegistryForTest } from '../../commands/registry'
import { SEARCH_DELAY_MS, type SearchRow } from '../../components/preset/SearchList'
import { clearLibraryQueriesForTest } from '../library/libraryQueries'
import { resetLibraryViewStoreForTest } from '../library/libraryViewStore'
import AgentPresetsSlot from './AgentPresetsSlot'
import { resetAgentPresetsCollapseForTest } from './agentPresetsCollapse'

// The search list's virtual window draws the rows that fit its height; jsdom lays nothing out.
const clientHeight = Object.getOwnPropertyDescriptor(HTMLElement.prototype, 'clientHeight')
beforeAll(() => {
  Object.defineProperty(HTMLElement.prototype, 'clientHeight', { configurable: true, get: () => 600 })
})
afterAll(() => {
  if (clientHeight) Object.defineProperty(HTMLElement.prototype, 'clientHeight', clientHeight)
})

const AGENT = '6f1c2b8e-1d2a-4c3b-9e4f-0a1b2c3d4e5f'
const A = 'team/a.yaml'
const B = 'team/b.yaml'

function agentView(over: Partial<AgentPresetsOk> = {}): AgentPresetsOk {
  return {
    agent_id: AGENT,
    name: 'reviewer',
    default_preset: true,
    presets: [A, B],
    cwd: 'D:/work',
    workspace_lock: null,
    backend: 'claude',
    mode: 'StreamJson',
    base_rev: 'rev-1',
    takes_presets: true,
    folders: [],
    conflicts: [],
    problems: [],
    notices: [],
    ...over,
  }
}

function preset(path: string): PresetGetOk {
  return {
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
  }
}

const searchRow = (path: string): SearchRow => ({ path, kind: 'Preset', name: path.split('/').pop()!, references: 0, description: '' })
const refusal = (code: string, reason: string, args: Record<string, unknown> = {}) =>
  new BusCommandError({ code, message: reason, args: { code: reason, ...args } })

function answer(key: string, value: unknown) {
  daemon.answers.set(key, value)
}
const calls = (name: string) => daemon.busCommand.mock.calls.filter(([n]) => n === name).map(([, args]) => args)

async function advance(ms = 0) {
  await act(async () => {
    await vi.advanceTimersByTimeAsync(ms)
  })
}

async function mount() {
  render(<AgentPresetsSlot slotId="s1" agentId={AGENT} title="Presets - reviewer" />)
  await advance()
}

const presetsList = () => screen.getByRole('list', { name: 'Presets' })
const shownPresets = () => within(presetsList()).getAllByRole('listitem').map(r => r.getAttribute('title'))
const row = (name: string) => screen.getByRole('listitem', { name })
const head = () => document.querySelector<HTMLElement>('[data-agent-area="Presets"]')!
const alertText = () => screen.queryAllByRole('alert').map(a => a.textContent)
const statusText = () => screen.queryAllByRole('status').map(a => a.textContent)
/** jsdom has no DataTransfer; the HTML5 backend needs only these members of it. */
function dataTransfer() {
  return { types: [] as string[], setData: vi.fn(), getData: () => '', dropEffect: 'none', effectAllowed: 'all' }
}
function deferred<T>() {
  let resolve!: (value: T) => void
  let reject!: (e: unknown) => void
  const promise = new Promise<T>((res, rej) => {
    resolve = res
    reject = rej
  })
  return { promise, resolve, reject }
}
/** × of a row, pressed as a person does — the press puts the focus on it first. */
function pressRemove(name: string) {
  const button = within(row(name)).getByRole('button', { name: `Remove ${name}` })
  button.focus()
  fireEvent.click(button)
  return button
}

beforeEach(() => {
  vi.useFakeTimers({ toFake: ['setTimeout', 'clearTimeout'] })
  __resetRegistryForTest()
  resetLibraryViewStoreForTest()
  Element.prototype.scrollIntoView = vi.fn()
  daemon.answers.clear()
  answer('agent.presets', agentView())
  answer('agent.launchBlocks', { agent_id: AGENT, name: 'reviewer', reasons: [] })
  answer('library.status', { daemon_id: 'd', mounts: [], config: '', suggested_new: '', root_generation: 7 })
  answer('library.refresh', { changed: 0, problems: [], no_kind: [], skipped_links: [], errors: [] })
  answer('library.list', { rows: [], folders: [], unavailable: [] } satisfies LibraryListOk)
  for (const path of [A, B, 'team/c.yaml', 'built-in/default']) answer(`preset.get ${path}`, preset(path))
  daemon.busCommand.mockReset()
  daemon.busCommand.mockImplementation(async (name, args) => {
    const path = (args as { path?: string }).path
    const value = daemon.answers.has(`${name} ${path}`) ? daemon.answers.get(`${name} ${path}`) : daemon.answers.get(name)
    if (value === undefined) throw new Error(`unexpected ${name} ${path}`)
    if (value instanceof Error) throw value
    return typeof value === 'function' ? (value as (a: unknown) => unknown)(args) : value
  })
  settings.hidden = ''
  settings.set.mockClear()
  shell.selection = []
  shell.invoke.mockReset()
  shell.invoke.mockImplementation(async cmd => {
    if (cmd !== 'view_states') return undefined
    return {
      revision: 1,
      libraries: shell.selection.map(([number, selection, kinds]) => ({
        revision: 1,
        number,
        state: {
          folder: null,
          selection,
          selection_kinds: kinds,
          expanded: [],
          show_builtin: true,
          widths: [],
          sort_column: null,
          sort_descending: false,
          filter: [],
        },
        can_back: false,
        can_forward: false,
      })),
      library_collapse: {},
      agent_presets: { working_folder: false, presets: false },
      selection: { revision: 1, libraries: shell.selection.map(([number, , kinds]) => ({ number, kinds, touched_at: null })) },
    }
  })
})

afterEach(() => {
  cleanup()
  clearLibraryQueriesForTest()
  resetAgentPresetsCollapseForTest()
  vi.useRealTimers()
})

describe('attach — "+" and "⇐" (agent.attachPreset)', () => {
  it('"+" searches presets only; a pick is attached at once after the selected attached row, and its answer is shown with no read', async () => {
    answer('library.list', (args: { query: string | null }) => ({
      rows: args.query === null ? [] : [searchRow('team/c.yaml'), searchRow(A)],
      folders: [],
      unavailable: [],
    }))
    answer('agent.attachPreset', { applied: ['team/c.yaml'], skipped: [], view: agentView({ presets: [A, 'team/c.yaml', B], base_rev: 'rev-2' }) })
    await mount()
    fireEvent.click(row('a.yaml'))
    fireEvent.click(within(head()).getByRole('button', { name: 'Add to Presets' }))
    const popover = screen.getByRole('dialog', { name: 'Search presets' })
    fireEvent.change(within(popover).getByRole('searchbox'), { target: { value: 'yaml' } })
    await advance(SEARCH_DELAY_MS)
    await advance()
    expect(calls('library.list').slice(-1)[0]).toEqual({ folder: null, query: 'yaml', kinds: ['Preset'] })
    // An attached preset is offered dimmed.
    const options = within(popover).getAllByRole('option')
    expect(options.find(o => o.getAttribute('data-search-path') === A)?.textContent).toContain('Already added')
    fireEvent.click(options.find(o => o.getAttribute('data-search-path') === 'team/c.yaml')!)
    await advance()
    expect(calls('agent.attachPreset')).toEqual([{ target: AGENT, presets: ['team/c.yaml'], after: A, root_generation: 7 }])
    expect(shownPresets()).toEqual(['built-in/default', A, 'team/c.yaml', B])
    expect(calls('agent.presets')).toHaveLength(1)
  })

  it('a refused "+" pick says why on the add result line and the next pick still goes after the selected row', async () => {
    answer('library.list', (args: { query: string | null }) => ({
      rows: args.query === null ? [] : [searchRow('team/c.yaml'), searchRow('team/d.yaml')],
      folders: [],
      unavailable: [],
    }))
    let attaches = 0
    answer('agent.attachPreset', () => {
      attaches += 1
      if (attaches === 1) throw refusal('CONFLICT', 'library-unavailable')
      return { applied: ['team/d.yaml'], skipped: [], view: agentView({ presets: [A, 'team/d.yaml', B] }) }
    })
    await mount()
    fireEvent.click(row('a.yaml'))
    fireEvent.click(within(head()).getByRole('button', { name: 'Add to Presets' }))
    const popover = screen.getByRole('dialog', { name: 'Search presets' })
    fireEvent.change(within(popover).getByRole('searchbox'), { target: { value: 'yaml' } })
    await advance(SEARCH_DELAY_MS)
    await advance()
    const pick = (path: string) => fireEvent.click(within(popover).getAllByRole('option').find(o => o.getAttribute('data-search-path') === path)!)
    pick('team/c.yaml')
    await advance()
    expect(statusText()).toContain('Not attached: the library cannot be read')
    pick('team/d.yaml')
    await advance()
    expect(calls('agent.attachPreset').map(a => (a as { after: string | null }).after)).toEqual([A, A])
    expect(shownPresets()).toEqual(['built-in/default', A, 'team/d.yaml', B])
  })

  it('each "+" opening keeps its own insertion point: a late answer of an earlier opening does not move it', async () => {
    answer('library.list', (args: { query: string | null }) => ({
      rows: args.query === null ? [] : [searchRow('team/c.yaml'), searchRow('team/d.yaml')],
      folders: [],
      unavailable: [],
    }))
    const first = deferred<unknown>()
    answer('agent.attachPreset', () =>
      calls('agent.attachPreset').length === 1
        ? first.promise
        : { applied: ['team/d.yaml'], skipped: [], view: agentView({ presets: [A, 'team/c.yaml', B, 'team/d.yaml'] }) },
    )
    await mount()
    const openAndSearch = async () => {
      fireEvent.click(within(head()).getByRole('button', { name: 'Add to Presets' }))
      const popover = screen.getByRole('dialog', { name: 'Search presets' })
      fireEvent.change(within(popover).getByRole('searchbox'), { target: { value: 'yaml' } })
      await advance(SEARCH_DELAY_MS)
      await advance()
      return popover
    }
    const pick = (popover: HTMLElement, path: string) =>
      fireEvent.click(within(popover).getAllByRole('option').find(o => o.getAttribute('data-search-path') === path)!)
    fireEvent.click(row('a.yaml'))
    pick(await openAndSearch(), 'team/c.yaml')
    await advance()
    fireEvent.keyDown(screen.getByRole('searchbox'), { key: 'Escape' })
    fireEvent.click(row('b.yaml'))
    const second = await openAndSearch()
    first.resolve({ applied: ['team/c.yaml'], skipped: [], view: agentView({ presets: [A, 'team/c.yaml', B] }) })
    await advance()
    pick(second, 'team/d.yaml')
    await advance()
    expect(calls('agent.attachPreset').map(a => (a as { after: string | null }).after)).toEqual([A, B])
  })

  it('"⇐" attaches the preset selection of the library slot touched last, at the end with no row selected', async () => {
    shell.selection = [[2, ['team/c.yaml'], ['preset']]]
    answer('agent.attachPreset', { applied: ['team/c.yaml'], skipped: [], view: agentView({ presets: [A, B, 'team/c.yaml'] }) })
    await mount()
    const fromLibrary = within(head()).getByRole('button', { name: 'Add selected preset' }) as HTMLButtonElement
    expect(fromLibrary.disabled).toBe(false)
    fireEvent.click(fromLibrary)
    await advance()
    expect(calls('agent.attachPreset')).toEqual([{ target: AGENT, presets: ['team/c.yaml'], after: null, root_generation: 7 }])
    expect(shownPresets()).toEqual(['built-in/default', A, B, 'team/c.yaml'])
  })

  it('"⇐" is off and says why while no library slot holds a preset selection', async () => {
    shell.selection = [[2, ['team/rules.md'], ['instruction']]]
    await mount()
    const fromLibrary = within(head()).getByRole('button', { name: 'Select a preset in a library slot first' }) as HTMLButtonElement
    expect(fromLibrary.disabled).toBe(true)
  })

  it('a partial ⇐ counts what the daemon attached and says what it skipped, with why, on the add result line', async () => {
    shell.selection = [[2, ['team/c.yaml', 'team/gone.yaml'], ['preset']]]
    answer('agent.attachPreset', {
      applied: ['team/c.yaml'],
      skipped: [{ item: 'team/gone.yaml', code: 'not-found', args: {} }],
      view: agentView({ presets: [A, B, 'team/c.yaml'] }),
    })
    await mount()
    fireEvent.click(within(head()).getByRole('button', { name: 'Add selected preset' }))
    await advance()
    expect(statusText()).toContain('1 added · 1 not attached — team/gone.yaml (not found in the library)')
  })

  it('a refused ⇐ attach says why on the add result line and the agent is read again', async () => {
    shell.selection = [[2, ['team/c.yaml'], ['preset']]]
    answer('agent.attachPreset', refusal('CONFLICT', 'library-unavailable', { mount: 'team' }))
    await mount()
    fireEvent.click(within(head()).getByRole('button', { name: 'Add selected preset' }))
    await advance()
    expect(statusText()).toContain('Not attached: the library folder team cannot be read')
    expect(calls('agent.presets')).toHaveLength(2)
    expect(shownPresets()).toEqual(['built-in/default', A, B])
  })

  it('a stale root generation reads the library status again too', async () => {
    shell.selection = [[2, ['team/c.yaml'], ['preset']]]
    answer('agent.attachPreset', refusal('CONFLICT', 'root-generation-stale'))
    await mount()
    expect(calls('library.status')).toHaveLength(1)
    fireEvent.click(within(head()).getByRole('button', { name: 'Add selected preset' }))
    await advance()
    expect(statusText()).toContain(
      'Not attached: the library folders changed since they were read — they are read again, try again',
    )
    expect(calls('library.status')).toHaveLength(2)
    expect(calls('agent.presets')).toHaveLength(2)
  })
})

describe('detach — × (agent.detachPreset)', () => {
  it('× on an attached preset detaches it at once; the focus moves to the row now in its place', async () => {
    answer('agent.detachPreset', agentView({ presets: [B] }))
    await mount()
    // The focus entering the slot is a re-fetch cause of its own (ADR-0426) — counted before the press.
    within(row('a.yaml')).getByRole('button', { name: 'Remove a.yaml' }).focus()
    await advance()
    const reads = calls('agent.presets').length
    pressRemove('a.yaml')
    await advance()
    expect(calls('agent.detachPreset')).toEqual([{ target: AGENT, presets: [A], root_generation: 7 }])
    expect(shownPresets()).toEqual(['built-in/default', B])
    expect(document.activeElement).toBe(row('b.yaml'))
    expect(calls('agent.presets')).toHaveLength(reads)
  })

  it('× on the last row puts the focus on the one before it', async () => {
    answer('agent.detachPreset', agentView({ presets: [A] }))
    await mount()
    pressRemove('b.yaml')
    await advance()
    expect(document.activeElement).toBe(row('a.yaml'))
  })

  it('a refused detach says why at the spot, reads the agent again and hands the focus back to the ×', async () => {
    answer('agent.detachPreset', refusal('INVALID_ARGUMENT', 'item-path-invalid'))
    await mount()
    const button = pressRemove('a.yaml')
    await advance()
    expect(alertText()).toContain('Not detached: not a library path')
    expect(calls('agent.presets')).toHaveLength(2)
    expect(document.activeElement).toBe(button)
  })
})

describe('detach — two in flight, the agent gone, another view of the agent', () => {
  it('two quick × go one at a time, each built from the answer before it; the focus ends on the row now in their place', async () => {
    answer('agent.presets', agentView({ presets: [A, B, 'team/c.yaml'] }))
    const answers = [deferred<AgentPresetsOk>(), deferred<AgentPresetsOk>()]
    answer('agent.detachPreset', () => answers[calls('agent.detachPreset').length - 1].promise)
    await mount()
    within(row('a.yaml')).getByRole('button', { name: 'Remove a.yaml' }).focus()
    await advance()
    pressRemove('a.yaml')
    pressRemove('b.yaml')
    await advance()
    expect(calls('agent.detachPreset')).toHaveLength(1)
    answers[0].resolve(agentView({ presets: [B, 'team/c.yaml'] }))
    await advance()
    expect(calls('agent.detachPreset').map(a => (a as { presets: string[] }).presets)).toEqual([[A], [B]])
    answers[1].resolve(agentView({ presets: ['team/c.yaml'] }))
    await advance()
    expect(shownPresets()).toEqual(['built-in/default', 'team/c.yaml'])
    expect(document.activeElement).toBe(row('c.yaml'))
  })

  it('a detach of an agent that is gone says so', async () => {
    answer('agent.detachPreset', new BusCommandError({ code: 'NOT_FOUND', message: 'no agent' }))
    await mount()
    pressRemove('a.yaml')
    await advance()
    expect(alertText()).toContain('Not detached: the agent no longer exists')
  })

  it('the answer goes into the shared cache: another slot of the same agent shows it at once, with no read', async () => {
    answer('agent.detachPreset', agentView({ presets: [B] }))
    render(
      <>
        <AgentPresetsSlot slotId="s1" agentId={AGENT} title="Presets - one" />
        <AgentPresetsSlot slotId="s2" agentId={AGENT} title="Presets - two" />
      </>,
    )
    await advance()
    const one = screen.getByRole('region', { name: 'Presets - one' })
    const two = screen.getByRole('region', { name: 'Presets - two' })
    const reads = calls('agent.presets').length
    fireEvent.click(within(within(one).getByRole('listitem', { name: 'a.yaml' })).getByRole('button', { name: 'Remove a.yaml' }))
    await advance()
    const titles = (slot: HTMLElement) =>
      within(within(slot).getByRole('list', { name: 'Presets' })).getAllByRole('listitem').map(r => r.getAttribute('title'))
    expect(titles(two)).toEqual(['built-in/default', B])
    expect(calls('agent.presets')).toHaveLength(reads)
  })
})

describe('relink and the edit queue', () => {
  it('× pressed while a relink of that row is pending is not sent: once the relink is through the row is stale, said and read again', async () => {
    const missing: ProblemRow = { kind: 'missing', item: 'team/gone.yaml', via: [], code: 'not-found', args: {} }
    answer('agent.presets', agentView({ presets: ['team/gone.yaml'], problems: [missing] }))
    answer('library.list', (args: { query: string | null }) => ({
      rows: args.query === null ? [] : [searchRow('team/new.yaml')],
      folders: [],
      unavailable: [],
    }))
    const relinked = deferred<unknown>()
    answer('library.relink', () => relinked.promise)
    await mount()
    fireEvent.click(within(row('gone.yaml')).getByRole('button', { name: 'Relink gone.yaml' }))
    const popover = screen.getByRole('dialog', { name: 'Replace gone.yaml with…' })
    await advance(SEARCH_DELAY_MS)
    await advance()
    fireEvent.click(within(popover).getAllByRole('option')[0])
    await advance()
    pressRemove('gone.yaml')
    await advance()
    expect(calls('agent.detachPreset')).toEqual([])
    answer('agent.presets', agentView({ presets: ['team/new.yaml'] }))
    relinked.resolve({ fixed: [{ from: 'team/gone.yaml', to: 'team/new.yaml' }], more: 0, written: [], skipped: [] })
    await advance()
    expect(calls('agent.detachPreset')).toEqual([])
    expect(alertText()).toContain('Not detached — the presets changed since they were read; they are shown as they are now.')
    expect(shownPresets()).toEqual(['built-in/default', 'team/new.yaml'])
  })
})

describe('detach built-in/default — the confirmation (ADR-0498 d2)', () => {
  it('asks first with the agreed text; Cancel sends nothing and hands the focus back to the ×', async () => {
    await mount()
    const button = pressRemove('Default (built-in)')
    const dialog = screen.getByRole('alertdialog')
    expect(within(dialog).getByRole('heading').textContent).toBe('Detach built-in/default?')
    expect(dialog.textContent).toContain('The agent loses the Engram guide, Engram messages and the control channel.')
    expect(dialog.textContent).toContain('Do not ask me again')
    expect(screen.getByTestId('detach-default-confirm').textContent).toBe('Detach')
    fireEvent.click(screen.getByTestId('detach-default-cancel'))
    await advance()
    expect(screen.queryByRole('alertdialog')).toBeNull()
    expect(calls('agent.detachPreset')).toEqual([])
    expect(document.activeElement).toBe(button)
  })

  it('Detach sends yes: true; the row goes and the focus moves to the row now in its place', async () => {
    answer('agent.detachPreset', agentView({ default_preset: false }))
    await mount()
    pressRemove('Default (built-in)')
    fireEvent.click(screen.getByTestId('detach-default-confirm'))
    await advance()
    expect(calls('agent.detachPreset')).toEqual([{ target: AGENT, presets: ['built-in/default'], yes: true, root_generation: 7 }])
    expect(shownPresets()).toEqual([A, B])
    expect(document.activeElement).toBe(row('a.yaml'))
  })

  it('"Do not ask me again" checked: the id is saved to the hidden set before the detach goes', async () => {
    answer('agent.detachPreset', agentView({ default_preset: false }))
    await mount()
    pressRemove('Default (built-in)')
    fireEvent.click(screen.getByTestId('detach-default-hide'))
    fireEvent.click(screen.getByTestId('detach-default-confirm'))
    await advance()
    expect(settings.set.mock.calls).toEqual([['confirm.hidden', 'detach-default']])
    expect(calls('agent.detachPreset')).toHaveLength(1)
  })

  it('hidden: no dialog — the detach goes at once with yes: true', async () => {
    settings.hidden = 'detach-default'
    answer('agent.detachPreset', agentView({ default_preset: false }))
    await mount()
    pressRemove('Default (built-in)')
    await advance()
    expect(screen.queryByRole('alertdialog')).toBeNull()
    expect(calls('agent.detachPreset')).toEqual([{ target: AGENT, presets: ['built-in/default'], yes: true, root_generation: 7 }])
  })
})

describe('reorder — ⋮⋮ / Alt+↑ / Alt+↓ (agent.reorderPresets)', () => {
  it('Alt+↓ sends the new order with the read base_rev; the answer is shown and the moved row keeps the focus', async () => {
    answer('agent.reorderPresets', agentView({ presets: [B, A], base_rev: 'rev-2' }))
    await mount()
    row('a.yaml').focus()
    fireEvent.keyDown(row('a.yaml'), { key: 'ArrowDown', altKey: true })
    await advance()
    expect(calls('agent.reorderPresets')).toEqual([{ target: AGENT, order: [B, A], base_rev: 'rev-1', root_generation: 7 }])
    expect(shownPresets()).toEqual(['built-in/default', B, A])
    expect(document.activeElement).toBe(row('a.yaml'))
    expect(calls('agent.presets')).toHaveLength(1)
  })

  it('a move after an answer carries that answer\'s base_rev', async () => {
    answer('agent.reorderPresets', (args: { order: string[] }) => agentView({ presets: args.order, base_rev: 'rev-2' }))
    await mount()
    fireEvent.keyDown(row('a.yaml'), { key: 'ArrowDown', altKey: true })
    await advance()
    fireEvent.keyDown(row('a.yaml'), { key: 'ArrowUp', altKey: true })
    await advance()
    expect(calls('agent.reorderPresets').map(a => (a as { base_rev: string }).base_rev)).toEqual(['rev-1', 'rev-2'])
  })

  it('a second Alt+↓ before the first answer waits for it and moves the row on from where the first left it', async () => {
    answer('agent.presets', agentView({ presets: [A, B, 'team/c.yaml'] }))
    const answers = [deferred<AgentPresetsOk>(), deferred<AgentPresetsOk>()]
    answer('agent.reorderPresets', () => answers[calls('agent.reorderPresets').length - 1].promise)
    await mount()
    fireEvent.keyDown(row('a.yaml'), { key: 'ArrowDown', altKey: true })
    fireEvent.keyDown(row('a.yaml'), { key: 'ArrowDown', altKey: true })
    await advance()
    expect(calls('agent.reorderPresets')).toHaveLength(1)
    answers[0].resolve(agentView({ presets: [B, A, 'team/c.yaml'], base_rev: 'rev-2' }))
    await advance()
    expect(calls('agent.reorderPresets')[1]).toEqual({ target: AGENT, order: [B, 'team/c.yaml', A], base_rev: 'rev-2', root_generation: 7 })
    answers[1].resolve(agentView({ presets: [B, 'team/c.yaml', A], base_rev: 'rev-3' }))
    await advance()
    expect(shownPresets()).toEqual(['built-in/default', B, 'team/c.yaml', A])
    expect(alertText()).toEqual([])
  })

  it('a drag started while a move is pending moves the row it started on to where the drop line showed, both found when its turn comes', async () => {
    answer('agent.presets', agentView({ presets: [A, B, 'team/c.yaml'] }))
    const answers = [deferred<AgentPresetsOk>(), deferred<AgentPresetsOk>()]
    answer('agent.reorderPresets', () => answers[calls('agent.reorderPresets').length - 1].promise)
    await mount()
    fireEvent.keyDown(row('a.yaml'), { key: 'ArrowDown', altKey: true })
    await advance()
    const transfer = dataTransfer()
    const handle = row('b.yaml').querySelector<HTMLElement>('[data-reorder-index]')!
    fireEvent.dragStart(handle, { dataTransfer: transfer })
    // The first move's answer re-draws the list mid-drag: the row the drag started on (b) is now first.
    answers[0].resolve(agentView({ presets: [B, A, 'team/c.yaml'], base_rev: 'rev-2' }))
    await advance()
    const target = row('c.yaml')
    fireEvent.dragEnter(target, { dataTransfer: transfer })
    fireEvent.dragOver(target, { dataTransfer: transfer })
    await advance()
    const shownEdge = target.querySelector('[data-drop-edge]')?.getAttribute('data-drop-edge')
    fireEvent.drop(target, { dataTransfer: transfer })
    fireEvent.dragEnd(handle, { dataTransfer: transfer })
    await advance()
    // The drop line showed b after c: b lands there, with the base_rev of the view its turn sees.
    expect(shownEdge).toBe('bottom')
    expect(calls('agent.reorderPresets')[1]).toEqual({ target: AGENT, order: [A, 'team/c.yaml', B], base_rev: 'rev-2', root_generation: 7 })
  })

  it('a stale base_rev: nothing moves, the line says the presets changed, and they are read again', async () => {
    answer('agent.reorderPresets', refusal('CONFLICT', 'rev-mismatch'))
    await mount()
    answer('agent.presets', agentView({ presets: [A, B, 'team/c.yaml'], base_rev: 'rev-3' }))
    fireEvent.keyDown(row('a.yaml'), { key: 'ArrowDown', altKey: true })
    await advance()
    expect(alertText()).toContain('Not moved — the presets changed since they were read; they are shown as they are now.')
    expect(calls('agent.presets')).toHaveLength(2)
    expect(shownPresets()).toEqual(['built-in/default', A, B, 'team/c.yaml'])
  })
})

describe('relink — [Relink] on a not-found attached preset (library.relink)', () => {
  it('opens "Replace <name> with…" over presets; a pick re-points it and the agent is read again', async () => {
    const missing: ProblemRow = { kind: 'missing', item: 'team/gone.yaml', via: [], code: 'not-found', args: {} }
    answer('agent.presets', agentView({ presets: ['team/gone.yaml'], problems: [missing] }))
    answer('library.list', (args: { query: string | null }) => ({
      rows: args.query === null ? [] : [searchRow('team/new.yaml')],
      folders: [],
      unavailable: [],
    }))
    answer('library.relink', { fixed: [{ from: 'team/gone.yaml', to: 'team/new.yaml' }], more: 0, written: [], skipped: [] })
    await mount()
    expect(row('gone.yaml').textContent).toContain('Not found')
    fireEvent.click(within(row('gone.yaml')).getByRole('button', { name: 'Relink gone.yaml' }))
    const popover = screen.getByRole('dialog', { name: 'Replace gone.yaml with…' })
    await advance(SEARCH_DELAY_MS)
    await advance()
    expect(calls('library.list').slice(-1)[0]).toEqual({ folder: null, query: 'gone', kinds: ['Preset'] })
    answer('agent.presets', agentView({ presets: ['team/new.yaml'] }))
    fireEvent.click(within(popover).getAllByRole('option')[0])
    await advance()
    expect(calls('library.relink')).toEqual([{ from: 'team/gone.yaml', to: 'team/new.yaml', root_generation: 7 }])
    expect(calls('agent.presets')).toHaveLength(2)
    expect(shownPresets()).toEqual(['built-in/default', 'team/new.yaml'])
    expect(document.activeElement).toBe(row('new.yaml'))
  })
})