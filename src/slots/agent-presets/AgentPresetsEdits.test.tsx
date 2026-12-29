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
const settings = vi.hoisted(() => ({ hidden: '' as string | undefined, hide: vi.fn(async (_id: string) => ({})) }))
vi.mock('../../api/settingsClient', () => ({
  settingsClient: {
    get: (key: string) => (key === 'confirm.hidden' ? settings.hidden : undefined),
    hideConfirm: (id: string) => settings.hide(id),
  },
}))

globalThis.IntersectionObserver = class {
  observe() {}
  disconnect() {}
} as unknown as typeof IntersectionObserver

import { BusCommandError, OutcomeUnknownError } from '../../api/agentClient'
import { installFakeDraftShell, removeFakeDraftShell } from '../../api/testing/fakeDraftShell'
import type { AgentPresetsOk, LibraryListOk, PresetGetOk, ProblemRow } from '../../api/busTypes'
import { __resetRegistryForTest } from '../../commands/registry'
import { RESULT_CLEAR_MS } from '../../components/preset/AddItemsPopover'
import { SEARCH_DELAY_MS, type SearchRow } from '../../components/preset/SearchList'
import { pressButton } from '../../components/ui/testing/pressButton'
import { clearLibraryQueriesForTest } from '../library/libraryQueries'
import { resetLibraryViewStoreForTest } from '../library/libraryViewStore'
import AgentPresetsSlot from './AgentPresetsSlot'
import { resetAgentPresetsCollapseForTest } from './agentPresetsCollapse'
import { promiseJobs } from './testing/promiseJobs'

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
    harness: 'claude',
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
  // A relink's reply goes on to the shell's drafts (ADR-0525 decision 3).
  installFakeDraftShell()
  __resetRegistryForTest()
  resetLibraryViewStoreForTest()
  Element.prototype.scrollIntoView = vi.fn()
  daemon.answers.clear()
  answer('agent.presets', agentView())
  answer('agent.launchBlocks', { agent_id: AGENT, name: 'reviewer', reasons: [] })
  answer('library.status', { daemon_id: 'd', mounts: [], config: '', suggested_new: '', root_generation: 7 })
  answer('library.refresh', { changed: 0, problems: [], no_kind: [], skipped_links: [], errors: [] })
  answer('library.list', { rows: [], folders: [], unavailable: [] } satisfies LibraryListOk)
  for (const path of [A, B, 'team/c.yaml', 'built-in/presets/default.yaml']) answer(`preset.get ${path}`, preset(path))
  daemon.busCommand.mockReset()
  daemon.busCommand.mockImplementation(async (name, args) => {
    const path = (args as { path?: string }).path
    const value = daemon.answers.has(`${name} ${path}`) ? daemon.answers.get(`${name} ${path}`) : daemon.answers.get(name)
    if (value === undefined) throw new Error(`unexpected ${name} ${path}`)
    if (value instanceof Error) throw value
    return typeof value === 'function' ? (value as (a: unknown) => unknown)(args) : value
  })
  settings.hidden = ''
  settings.hide.mockClear()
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
          locked: null,
        },
        can_back: false,
        can_forward: false,
      })),
      library_collapse: {},
      agent_presets: { working_folder: false, presets: false },
      selection: { revision: 1, libraries: shell.selection.map(([number, paths, kinds]) => ({ number, paths, kinds, stamp: null })) },
    }
  })
})

afterEach(() => {
  cleanup()
  removeFakeDraftShell()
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
    expect(shownPresets()).toEqual(['built-in/presets/default.yaml', A, 'team/c.yaml', B])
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
    expect(shownPresets()).toEqual(['built-in/presets/default.yaml', A, 'team/d.yaml', B])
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
    expect(fromLibrary.getAttribute('aria-disabled')).toBeNull()
    fireEvent.click(fromLibrary)
    await advance()
    expect(calls('agent.attachPreset')).toEqual([{ target: AGENT, presets: ['team/c.yaml'], after: null, root_generation: 7 }])
    expect(shownPresets()).toEqual(['built-in/presets/default.yaml', A, B, 'team/c.yaml'])
  })

  // ADR-0524 d5 · PRD R24: the agent slot's ⇐ asks nothing — it dims only on what the summary tells.
  it.each([
    ['no library slot holds a selection', [[2, [], []]], 'Select a preset in a library slot first', true],
    ['the known kinds hold no preset', [[2, ['team/rules.md'], ['instruction']]], 'Another kind of item', true],
    ['every selected path is attached', [[2, [A, B], ['preset']]], 'Already added', true],
    ['the kinds are not known yet (a reveal)', [[2, ['team/rules.md'], []]], 'Add selected preset', false],
    ['a mixed selection', [[2, ['team/rules.md', 'team/c.yaml'], ['instruction', 'preset']]], 'Add selected preset', false],
  ] as [string, [number, string[], string[]][], string, boolean][])('"⇐" when %s', async (_what, selection, tooltip, off) => {
    shell.selection = selection
    await mount()
    const fromLibrary = within(head()).getByRole('button', { name: tooltip }) as HTMLButtonElement
    expect(fromLibrary.getAttribute('aria-disabled')).toBe(off ? 'true' : null)
  })

  // ADR-0524 d3: the lock is a library slot's — the agent preset slot has none.
  it('the agent preset slot has no lock', async () => {
    await mount()
    expect(screen.queryByRole('button', { name: 'Keep this preset in the editor' })).toBeNull()
  })

  it('a mixed ⇐ sends every selected path; the daemon names what it skipped', async () => {
    shell.selection = [[2, ['team/rules.md', 'team/c.yaml'], ['instruction', 'preset']]]
    answer('agent.attachPreset', {
      applied: ['team/c.yaml'],
      skipped: [{ item: 'team/rules.md', code: 'wrong-kind', args: {} }],
      view: agentView({ presets: [A, B, 'team/c.yaml'] }),
    })
    await mount()
    fireEvent.click(within(head()).getByRole('button', { name: 'Add selected preset' }))
    await advance()
    expect((calls('agent.attachPreset')[0] as { presets: string[] }).presets).toEqual(['team/rules.md', 'team/c.yaml'])
    expect(statusText()).toContain('1 added · 1 not attached — team/rules.md (not a preset)')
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
    expect(shownPresets()).toEqual(['built-in/presets/default.yaml', A, B])
  })

  it('an attach that got no answer says it may have been made — not "Not attached" — and the agent is read again', async () => {
    shell.selection = [[2, ['team/c.yaml'], ['preset']]]
    answer('agent.attachPreset', new OutcomeUnknownError('connection lost'))
    await mount()
    fireEvent.click(within(head()).getByRole('button', { name: 'Add selected preset' }))
    await advance()
    expect(statusText()).toEqual(['Engram did not answer in time. The change may or may not have been made — check the list.'])
    expect(calls('agent.presets')).toHaveLength(2)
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
    expect(shownPresets()).toEqual(['built-in/presets/default.yaml', B])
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
  it('a detach refused after "+" was pressed leaves the popover open with the focus in its search', async () => {
    const detached = deferred<unknown>()
    answer('agent.detachPreset', () => detached.promise)
    await mount()
    pressRemove('a.yaml')
    await advance()
    pressButton(within(head()).getByRole('button', { name: 'Add to Presets' }))
    await advance()
    const search = within(screen.getByRole('dialog', { name: 'Search presets' })).getByRole('searchbox')
    expect(document.activeElement).toBe(search)
    detached.reject(refusal('CONFLICT', 'library-unavailable'))
    await advance()
    expect(alertText().some(text => text?.startsWith('Not detached'))).toBe(true)
    expect(screen.queryByRole('dialog', { name: 'Search presets' })).not.toBeNull()
    expect(document.activeElement).toBe(search)
  })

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
    expect(shownPresets()).toEqual(['built-in/presets/default.yaml', 'team/c.yaml'])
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
    expect(titles(two)).toEqual(['built-in/presets/default.yaml', B])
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
    expect(shownPresets()).toEqual(['built-in/presets/default.yaml', 'team/new.yaml'])
  })
})

describe('detach built-in/presets/default.yaml — the confirmation (ADR-0498 d2)', () => {
  it('asks first with the agreed text; Cancel sends nothing and hands the focus back to the ×', async () => {
    await mount()
    const button = pressRemove('Default (built-in)')
    const dialog = screen.getByRole('alertdialog')
    expect(within(dialog).getByRole('heading').textContent).toBe('Detach Default (built-in)?')
    expect(dialog.textContent).toContain('The agent loses the Engram guide, Engram messages and the control channel.')
    expect(dialog.textContent).toContain('Do not ask me again')
    expect(screen.getByTestId('detach-default-confirm').textContent).toBe('Detach')
    // ui-rules R34: it can be attached again.
    expect(screen.getByTestId('detach-default-confirm').hasAttribute('data-danger')).toBe(false)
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
    expect(calls('agent.detachPreset')).toEqual([{ target: AGENT, presets: ['built-in/presets/default.yaml'], yes: true, root_generation: 7 }])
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
    expect(settings.hide.mock.calls).toEqual([['detach-default']])
    expect(calls('agent.detachPreset')).toHaveLength(1)
  })

  it('hidden: no dialog — the detach goes at once with yes: true', async () => {
    settings.hidden = 'detach-default'
    answer('agent.detachPreset', agentView({ default_preset: false }))
    await mount()
    pressRemove('Default (built-in)')
    await advance()
    expect(screen.queryByRole('alertdialog')).toBeNull()
    expect(calls('agent.detachPreset')).toEqual([{ target: AGENT, presets: ['built-in/presets/default.yaml'], yes: true, root_generation: 7 }])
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
    expect(shownPresets()).toEqual(['built-in/presets/default.yaml', B, A])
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
    expect(shownPresets()).toEqual(['built-in/presets/default.yaml', B, 'team/c.yaml', A])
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

  it('a drag started before a queued move re-draws the list may drop on the row now at its start place', async () => {
    answer('agent.presets', agentView({ presets: [A, B, 'team/c.yaml'] }))
    const answers = [deferred<AgentPresetsOk>(), deferred<AgentPresetsOk>()]
    answer('agent.reorderPresets', () => answers[calls('agent.reorderPresets').length - 1].promise)
    await mount()
    fireEvent.keyDown(row('a.yaml'), { key: 'ArrowDown', altKey: true })
    await advance()
    const transfer = dataTransfer()
    const handle = row('b.yaml').querySelector<HTMLElement>('[data-reorder-index]')!
    fireEvent.dragStart(handle, { dataTransfer: transfer })
    // The answer re-draws the list mid-drag: b is first, and a now sits where b was when the drag began.
    answers[0].resolve(agentView({ presets: [B, A, 'team/c.yaml'], base_rev: 'rev-2' }))
    await advance()
    const target = row('a.yaml')
    fireEvent.dragEnter(target, { dataTransfer: transfer })
    fireEvent.dragOver(target, { dataTransfer: transfer })
    await advance()
    const shownEdge = target.querySelector('[data-drop-edge]')?.getAttribute('data-drop-edge')
    fireEvent.drop(target, { dataTransfer: transfer })
    fireEvent.dragEnd(handle, { dataTransfer: transfer })
    await advance()
    expect(shownEdge).toBe('bottom')
    expect(calls('agent.reorderPresets')[1]).toEqual({ target: AGENT, order: [A, B, 'team/c.yaml'], base_rev: 'rev-2', root_generation: 7 })
  })

  it('a stale base_rev: nothing moves, the line says the presets changed, and they are read again', async () => {
    answer('agent.reorderPresets', refusal('CONFLICT', 'rev-mismatch'))
    await mount()
    answer('agent.presets', agentView({ presets: [A, B, 'team/c.yaml'], base_rev: 'rev-3' }))
    fireEvent.keyDown(row('a.yaml'), { key: 'ArrowDown', altKey: true })
    await advance()
    expect(alertText()).toContain('Not moved — the presets changed since they were read; they are shown as they are now.')
    expect(calls('agent.presets')).toHaveLength(2)
    expect(shownPresets()).toEqual(['built-in/presets/default.yaml', A, B, 'team/c.yaml'])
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
    expect(shownPresets()).toEqual(['built-in/presets/default.yaml', 'team/new.yaml'])
    expect(document.activeElement).toBe(row('new.yaml'))
  })
})
describe('one edit in flight per slot (ADR-0503 d9)', () => {
  const missing: ProblemRow = { kind: 'missing', item: 'team/gone.yaml', via: [], code: 'not-found', args: {} }
  const relinkedAnswer = { fixed: [{ from: 'team/gone.yaml', to: 'team/new.yaml' }], more: 0, written: [], skipped: [] }
  async function pickRelink() {
    fireEvent.click(within(row('gone.yaml')).getByRole('button', { name: 'Relink gone.yaml' }))
    const popover = screen.getByRole('dialog', { name: 'Replace gone.yaml with…' })
    await advance(SEARCH_DELAY_MS)
    await advance()
    fireEvent.click(within(popover).getAllByRole('option')[0])
    await advance()
  }
  beforeEach(() => {
    answer('library.list', (args: { query: string | null }) => ({
      rows: args.query === null ? [] : [searchRow('team/new.yaml')],
      folders: [],
      unavailable: [],
    }))
  })

  it('× pressed after a relink pick waits for that relink, though the mounts read it goes under is still out', async () => {
    answer('agent.presets', agentView({ presets: ['team/gone.yaml', A], problems: [missing] }))
    await mount()
    const mounts = deferred<unknown>()
    answer('library.status', () => mounts.promise)
    answer('library.relink', relinkedAnswer)
    answer('agent.detachPreset', agentView({ presets: ['team/new.yaml'] }))
    await pickRelink()
    pressRemove('a.yaml')
    await advance()
    expect(calls('library.relink')).toEqual([])
    expect(calls('agent.detachPreset')).toEqual([])
    answer('agent.presets', agentView({ presets: ['team/new.yaml', A] }))
    mounts.resolve({ daemon_id: 'd', mounts: [], config: '', suggested_new: '', root_generation: 7 })
    await advance()
    const order = daemon.busCommand.mock.calls.map(([name]) => name).filter(name => name === 'library.relink' || name === 'agent.detachPreset')
    expect(order).toEqual(['library.relink', 'agent.detachPreset'])
  })

  it('when the read after a relink fails, the next edit reads the agent first: a row the relink re-pointed is stale', async () => {
    const error = vi.spyOn(console, 'error').mockImplementation(() => {})
    answer('agent.presets', agentView({ presets: ['team/gone.yaml'], problems: [missing] }))
    await mount()
    const relinked = deferred<unknown>()
    answer('library.relink', () => relinked.promise)
    answer('agent.detachPreset', agentView({ presets: [] }))
    await pickRelink()
    pressRemove('gone.yaml')
    await advance()
    let reads = 0
    answer('agent.presets', () => {
      reads += 1
      if (reads === 1) throw new Error('daemon busy')
      return agentView({ presets: ['team/new.yaml'] })
    })
    relinked.resolve(relinkedAnswer)
    await advance()
    expect(calls('agent.detachPreset')).toEqual([])
    expect(alertText()).toContain('Not detached — the presets changed since they were read; they are shown as they are now.')
    expect(shownPresets()).toEqual(['built-in/presets/default.yaml', 'team/new.yaml'])
    expect(error).toHaveBeenCalled()
    error.mockRestore()
  })

  it('Alt+↓ on the drawn last row while an Alt+↑ of it is pending moves it back when its turn comes', async () => {
    answer('agent.presets', agentView({ presets: [A, B, 'team/c.yaml'] }))
    const answers = [deferred<AgentPresetsOk>(), deferred<AgentPresetsOk>()]
    answer('agent.reorderPresets', () => answers[calls('agent.reorderPresets').length - 1].promise)
    await mount()
    row('c.yaml').focus()
    fireEvent.keyDown(row('c.yaml'), { key: 'ArrowUp', altKey: true })
    fireEvent.keyDown(row('c.yaml'), { key: 'ArrowDown', altKey: true })
    await advance()
    expect(calls('agent.reorderPresets')).toEqual([{ target: AGENT, order: [A, 'team/c.yaml', B], base_rev: 'rev-1', root_generation: 7 }])
    answers[0].resolve(agentView({ presets: [A, 'team/c.yaml', B], base_rev: 'rev-2' }))
    await advance()
    expect(calls('agent.reorderPresets')[1]).toEqual({ target: AGENT, order: [A, B, 'team/c.yaml'], base_rev: 'rev-2', root_generation: 7 })
  })

  it('a drag down onto a row that is not the last lands right after that row', async () => {
    answer('agent.presets', agentView({ presets: [A, B, 'team/c.yaml', 'team/d.yaml'] }))
    answer('agent.reorderPresets', (args: { order: string[] }) => agentView({ presets: args.order, base_rev: 'rev-2' }))
    await mount()
    const transfer = dataTransfer()
    const handle = row('a.yaml').querySelector<HTMLElement>('[data-reorder-index]')!
    const target = row('c.yaml')
    fireEvent.dragStart(handle, { dataTransfer: transfer })
    fireEvent.dragEnter(target, { dataTransfer: transfer })
    fireEvent.dragOver(target, { dataTransfer: transfer })
    fireEvent.drop(target, { dataTransfer: transfer })
    fireEvent.dragEnd(handle, { dataTransfer: transfer })
    await advance()
    expect(calls('agent.reorderPresets')).toEqual([{ target: AGENT, order: [B, 'team/c.yaml', A, 'team/d.yaml'], base_rev: 'rev-1', root_generation: 7 }])
  })
})

describe('the pinned "Built in" group under "+"', () => {
  it('while the Default slot is off, a pick of the pinned built-in/presets/default.yaml attaches it; it then shows as already added, the focus kept in the search', async () => {
    answer('agent.presets', agentView({ default_preset: false }))
    answer('agent.attachPreset', { applied: ['built-in/presets/default.yaml'], skipped: [], view: agentView({ default_preset: true }) })
    await mount()
    expect(shownPresets()).toEqual([A, B])
    fireEvent.click(within(head()).getByRole('button', { name: 'Add to Presets' }))
    const popover = screen.getByRole('dialog', { name: 'Search presets' })
    await advance()
    const pinned = () => within(within(popover).getByRole('group', { name: 'Built in' })).getByRole('button', { name: /^Default \(built-in\)/ })
    expect(pinned().getAttribute('aria-disabled')).toBeNull()
    pinned().focus()
    fireEvent.click(pinned())
    await advance()
    expect(calls('agent.attachPreset')).toEqual([{ target: AGENT, presets: ['built-in/presets/default.yaml'], after: null, root_generation: 7 }])
    expect(shownPresets()).toEqual(['built-in/presets/default.yaml', A, B])
    expect(pinned().getAttribute('aria-disabled')).toBe('true')
    expect(pinned().textContent).toContain('Already added')
    expect(document.activeElement).toBe(within(popover).getByRole('searchbox'))
    // Already added: a second press sends nothing.
    fireEvent.click(pinned())
    await advance()
    expect(calls('agent.attachPreset')).toHaveLength(1)
  })

  it('while the Default slot is on, the pinned row shows dimmed as already added, and the search does not list built-in/presets/default.yaml again', async () => {
    answer('library.list', (args: { query: string | null }) => ({
      rows: args.query === null ? [] : [searchRow('built-in/presets/default.yaml'), searchRow('team/c.yaml')],
      folders: [],
      unavailable: [],
    }))
    await mount()
    fireEvent.click(within(head()).getByRole('button', { name: 'Add to Presets' }))
    const popover = screen.getByRole('dialog', { name: 'Search presets' })
    const pinned = within(within(popover).getByRole('group', { name: 'Built in' })).getByRole('button', { name: /^Default \(built-in\)/ })
    expect(pinned.getAttribute('aria-disabled')).toBe('true')
    // A key press on it does nothing, so the focus stays on it.
    pinned.focus()
    fireEvent.click(pinned)
    expect(document.activeElement).toBe(pinned)
    fireEvent.change(within(popover).getByRole('searchbox'), { target: { value: 'default' } })
    await advance(SEARCH_DELAY_MS)
    await advance()
    expect(within(popover).getAllByRole('option').map(o => o.getAttribute('data-search-path'))).toEqual(['team/c.yaml'])
    expect(calls('agent.attachPreset')).toEqual([])
  })
})

describe('FIX round — lines cleared at the press, picks queued at the pick', () => {
  const missing: ProblemRow = { kind: 'missing', item: 'team/gone.yaml', via: [], code: 'not-found', args: {} }
  async function pickRelink() {
    fireEvent.click(within(row('gone.yaml')).getByRole('button', { name: 'Relink gone.yaml' }))
    const popover = screen.getByRole('dialog', { name: 'Replace gone.yaml with…' })
    await advance(SEARCH_DELAY_MS)
    await advance()
    fireEvent.click(within(popover).getAllByRole('option')[0])
    await advance()
  }
  beforeEach(() => {
    answer('library.list', (args: { query: string | null }) => ({
      rows: args.query === null ? [] : [searchRow('team/new.yaml')],
      folders: [],
      unavailable: [],
    }))
  })

  it("a relink's refusal stays shown when a × pressed before it answered takes its turn", async () => {
    answer('agent.presets', agentView({ presets: ['team/gone.yaml', A], problems: [missing] }))
    await mount()
    const relinked = deferred<unknown>()
    answer('library.relink', () => relinked.promise)
    answer('agent.detachPreset', agentView({ presets: ['team/gone.yaml'], problems: [missing] }))
    await pickRelink()
    pressRemove('a.yaml')
    await advance()
    relinked.reject(refusal('NOT_FOUND', 'not-found'))
    await advance()
    expect(calls('agent.detachPreset')).toHaveLength(1)
    expect(statusText().some(text => text?.startsWith('Not relinked'))).toBe(true)
  })

  it("a refused ×'s reason stays shown when an Alt+↓ pressed before it answered takes its turn", async () => {
    answer('agent.presets', agentView({ presets: [A, B, 'team/c.yaml'] }))
    const detached = deferred<unknown>()
    answer('agent.detachPreset', () => detached.promise)
    answer('agent.reorderPresets', (args: { order: string[] }) => agentView({ presets: args.order, base_rev: 'rev-2' }))
    await mount()
    pressRemove('a.yaml')
    fireEvent.keyDown(row('b.yaml'), { key: 'ArrowDown', altKey: true })
    await advance()
    detached.reject(refusal('CONFLICT', 'library-unavailable'))
    await advance()
    expect(calls('agent.reorderPresets')).toHaveLength(1)
    expect(alertText().some(text => text?.startsWith('Not detached'))).toBe(true)
  })

  it('picks made while an earlier pick is attaching, then Alt+↓, go in press order', async () => {
    answer('library.list', (args: { query: string | null }) => ({
      rows: args.query === null ? [] : [searchRow('team/c.yaml'), searchRow('team/d.yaml')],
      folders: [],
      unavailable: [],
    }))
    const first = deferred<unknown>()
    let presets = [A, B]
    const attachAnswer = (args: { presets: string[]; after: string | null }) => {
      const at = args.after === null ? presets.length : presets.indexOf(args.after) + 1
      presets = [...presets.slice(0, at), ...args.presets, ...presets.slice(at)]
      return { applied: args.presets, skipped: [], view: agentView({ presets }) }
    }
    answer('agent.attachPreset', (args: { presets: string[]; after: string | null }) =>
      calls('agent.attachPreset').length === 1 ? first.promise.then(() => attachAnswer(args)) : attachAnswer(args),
    )
    answer('agent.reorderPresets', (args: { order: string[] }) => {
      presets = args.order
      return agentView({ presets })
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
    pick('team/d.yaml')
    fireEvent.keyDown(within(popover).getByRole('searchbox'), { key: 'Escape' })
    fireEvent.keyDown(row('a.yaml'), { key: 'ArrowDown', altKey: true })
    await advance()
    first.resolve(undefined)
    await advance()
    const order = daemon.busCommand.mock.calls.map(([name]) => name).filter(name => name === 'agent.attachPreset' || name === 'agent.reorderPresets')
    expect(order).toEqual(['agent.attachPreset', 'agent.attachPreset', 'agent.reorderPresets'])
    expect(calls('agent.attachPreset').map(a => (a as { after: string | null }).after)).toEqual([A, 'team/c.yaml'])
    expect(presets).toEqual(['team/c.yaml', A, 'team/d.yaml', B])
  })

  it('a relink lost to a transport failure leaves the next edit to read the agent first', async () => {
    const error = vi.spyOn(console, 'error').mockImplementation(() => {})
    answer('agent.presets', agentView({ presets: ['team/gone.yaml'], problems: [missing] }))
    await mount()
    const relinked = deferred<unknown>()
    answer('library.relink', () => relinked.promise)
    answer('agent.detachPreset', agentView({ presets: [] }))
    await pickRelink()
    pressRemove('gone.yaml')
    await advance()
    // The link dropped after the daemon applied it: the agent now holds the new path.
    answer('agent.presets', agentView({ presets: ['team/new.yaml'] }))
    relinked.reject(new Error('link lost'))
    await advance()
    expect(calls('agent.detachPreset')).toEqual([])
    expect(alertText()).toContain('Not detached — the presets changed since they were read; they are shown as they are now.')
    error.mockRestore()
  })

  it('Alt+↓ on the drawn last row while an attach is queued clears the lines at its press and moves the row past what the attach added', async () => {
    shell.selection = [[2, ['team/d.yaml'], ['preset']]]
    answer('agent.presets', agentView({ presets: [A, B, 'team/c.yaml'] }))
    const detached = deferred<unknown>()
    answer('agent.detachPreset', () => detached.promise)
    const attached = deferred<unknown>()
    answer('agent.attachPreset', () => attached.promise)
    answer('agent.reorderPresets', (args: { order: string[] }) => agentView({ presets: args.order, base_rev: 'rev-3' }))
    await mount()
    pressRemove('a.yaml')
    fireEvent.click(within(head()).getByRole('button', { name: 'Add selected preset' }))
    await advance()
    detached.reject(refusal('CONFLICT', 'library-unavailable'))
    await advance()
    expect(alertText().some(text => text?.startsWith('Not detached'))).toBe(true)
    row('c.yaml').focus()
    fireEvent.keyDown(row('c.yaml'), { key: 'ArrowDown', altKey: true })
    expect(alertText().some(text => text?.startsWith('Not detached'))).toBe(false)
    attached.resolve({ applied: ['team/d.yaml'], skipped: [], view: agentView({ presets: [A, B, 'team/c.yaml', 'team/d.yaml'], base_rev: 'rev-2' }) })
    await advance()
    expect(calls('agent.reorderPresets')).toEqual([{ target: AGENT, order: [A, B, 'team/d.yaml', 'team/c.yaml'], base_rev: 'rev-2', root_generation: 7 }])
  })

  it('Alt+↑ on the first row moves nothing and leaves the lines as they are', async () => {
    answer('agent.detachPreset', refusal('CONFLICT', 'library-unavailable'))
    await mount()
    pressRemove('b.yaml')
    await advance()
    const line = alertText().find(text => text?.startsWith('Not detached'))
    expect(line).toBeDefined()
    fireEvent.keyDown(row('a.yaml'), { key: 'ArrowUp', altKey: true })
    await advance()
    expect(calls('agent.reorderPresets')).toEqual([])
    expect(alertText()).toContain(line)
  })

  it('after an answer equal to the view drawn, Alt+↑ on the first row with nothing queued still leaves the lines', async () => {
    shell.selection = [[2, ['team/c.yaml'], ['preset']]]
    // The cache keeps the drawn object for an answer equal to it.
    answer('agent.attachPreset', { applied: [], skipped: [], view: agentView() })
    answer('agent.detachPreset', refusal('CONFLICT', 'library-unavailable'))
    await mount()
    fireEvent.click(within(head()).getByRole('button', { name: 'Add selected preset' }))
    await advance()
    expect(calls('agent.attachPreset')).toHaveLength(1)
    pressRemove('b.yaml')
    await advance()
    const line = alertText().find(text => text?.startsWith('Not detached'))
    expect(line).toBeDefined()
    fireEvent.keyDown(row('a.yaml'), { key: 'ArrowUp', altKey: true })
    expect(alertText()).toContain(line)
    await advance()
    expect(calls('agent.reorderPresets')).toEqual([])
    expect(alertText()).toContain(line)
  })

  it('a move answered with the view drawn still puts the focus on the moved row', async () => {
    const moved = deferred<AgentPresetsOk>()
    answer('agent.reorderPresets', () => moved.promise)
    await mount()
    row('a.yaml').focus()
    fireEvent.keyDown(row('a.yaml'), { key: 'ArrowDown', altKey: true })
    await advance()
    act(() => row('b.yaml').focus())
    // Another hand moved it back meanwhile: the answer equals the view drawn, and the cache keeps the drawn object.
    moved.resolve(agentView())
    await advance()
    expect(shownPresets()).toEqual(['built-in/presets/default.yaml', A, B])
    expect(document.activeElement).toBe(row('a.yaml'))
  })

  it('Alt+↓ on the drawn last row after a move answered but before the list is drawn again clears the lines at its press', async () => {
    answer('agent.presets', agentView({ presets: [A, B, 'team/c.yaml'] }))
    const detached = deferred<unknown>()
    answer('agent.detachPreset', () => detached.promise)
    const moved = deferred<AgentPresetsOk>()
    answer('agent.reorderPresets', (args: { order: string[] }) =>
      calls('agent.reorderPresets').length === 1 ? moved.promise : agentView({ presets: args.order, base_rev: 'rev-3' }),
    )
    await mount()
    pressRemove('a.yaml')
    fireEvent.keyDown(row('b.yaml'), { key: 'ArrowDown', altKey: true })
    await advance()
    detached.reject(refusal('CONFLICT', 'library-unavailable'))
    await advance()
    expect(alertText().some(text => text?.startsWith('Not detached'))).toBe(true)
    // The move answers and leaves the queue; the cache tells the editor in a setTimeout 0, which the fake clock holds — so the list
    //   is not drawn again yet.
    moved.resolve(agentView({ presets: [A, 'team/c.yaml', B], base_rev: 'rev-2' }))
    await act(() => promiseJobs())
    expect(shownPresets()).toEqual(['built-in/presets/default.yaml', A, B, 'team/c.yaml'])
    fireEvent.keyDown(row('c.yaml'), { key: 'ArrowDown', altKey: true })
    expect(alertText().some(text => text?.startsWith('Not detached'))).toBe(false)
    await advance()
    expect(calls('agent.reorderPresets')[1]).toEqual({ target: AGENT, order: [A, B, 'team/c.yaml'], base_rev: 'rev-2', root_generation: 7 })
  })
})

describe('after a relink — the result line and the expanded rows', () => {
  const missing: ProblemRow = { kind: 'missing', item: 'team/gone.yaml', via: [], code: 'not-found', args: {} }
  async function relink(answerOf: unknown) {
    answer('library.relink', answerOf)
    answer('agent.presets', agentView({ presets: ['team/new.yaml', A] }))
    fireEvent.click(within(row('gone.yaml')).getByRole('button', { name: 'Relink gone.yaml' }))
    const popover = screen.getByRole('dialog', { name: 'Replace gone.yaml with…' })
    await advance(SEARCH_DELAY_MS)
    await advance()
    fireEvent.click(within(popover).getAllByRole('option')[0])
    await advance()
  }
  beforeEach(() => {
    answer('agent.presets', agentView({ presets: ['team/gone.yaml', A], problems: [missing] }))
    answer('preset.get team/new.yaml', preset('team/new.yaml'))
    answer('library.list', (args: { query: string | null }) => ({
      rows: args.query === null ? [] : [searchRow('team/new.yaml')],
      folders: [],
      unavailable: [],
    }))
  })
  const fixed = { fixed: [{ from: 'team/gone.yaml', to: 'team/new.yaml' }], more: 0, written: [], skipped: [] }

  it('"Relinked" goes after RESULT_CLEAR_MS', async () => {
    await mount()
    await relink(fixed)
    expect(statusText()).toContain('Relinked')
    await advance(RESULT_CLEAR_MS - 1)
    expect(statusText()).toContain('Relinked')
    await advance(1)
    expect(statusText()).not.toContain('Relinked')
  })

  it('"Relinked" goes at the next edit', async () => {
    answer('agent.detachPreset', agentView({ presets: ['team/new.yaml'] }))
    await mount()
    await relink(fixed)
    expect(statusText()).toContain('Relinked')
    pressRemove('a.yaml')
    await advance()
    expect(calls('agent.detachPreset')).toHaveLength(1)
    expect(statusText()).not.toContain('Relinked')
  })

  it('a warning stays past RESULT_CLEAR_MS', async () => {
    await mount()
    await relink({ ...fixed, skipped: [{ path: 'team/q.yaml', code: 'library-unavailable', args: {} }] })
    const line = statusText().find(text => text?.startsWith('Relinked'))
    expect(line).toContain('1 file could not be rewritten')
    await advance(RESULT_CLEAR_MS)
    expect(statusText()).toContain(line)
  })

  it('an expanded row stays expanded under its new path', async () => {
    await mount()
    fireEvent.click(row('gone.yaml'))
    await advance()
    expect(row('gone.yaml').getAttribute('data-expanded')).toBe('true')
    await relink(fixed)
    expect(row('new.yaml').getAttribute('data-expanded')).toBe('true')
    // Expanded, it reads what the preset now named holds and lists it. The fake clock moves a setTimeout(0) set inside one of its
    //   ticks (TanStack's notify, after that read) 1 ms on, so 0 ms of virtual time does not reach it.
    expect(calls('preset.get')).toContainEqual({ path: 'team/new.yaml' })
    await advance(1)
    expect(screen.getByRole('list', { name: 'new' })).toBeTruthy()
  })
})

describe('round 3 — every edit enters the queue at its press', () => {
  it('⇐ then Alt+↓ pressed while ⇐ still attaches go in press order', async () => {
    shell.selection = [[2, ['team/c.yaml'], ['preset']]]
    let presets = [A, B]
    const held = deferred<void>()
    answer('agent.attachPreset', async (args: { presets: string[]; after: string | null }) => {
      await held.promise
      const at = args.after === null ? presets.length : presets.indexOf(args.after) + 1
      presets = [...presets.slice(0, at), ...args.presets, ...presets.slice(at)]
      return { applied: args.presets, skipped: [], view: agentView({ presets }) }
    })
    answer('agent.reorderPresets', (args: { order: string[] }) => {
      presets = args.order
      return agentView({ presets })
    })
    await mount()
    fireEvent.click(row('a.yaml'))
    fireEvent.click(within(head()).getByRole('button', { name: 'Add selected preset' }))
    fireEvent.keyDown(row('a.yaml'), { key: 'ArrowDown', altKey: true })
    await advance()
    expect(calls('agent.reorderPresets')).toEqual([])
    held.resolve()
    await advance()
    const order = daemon.busCommand.mock.calls.map(([name]) => name).filter(name => name === 'agent.attachPreset' || name === 'agent.reorderPresets')
    expect(order).toEqual(['agent.attachPreset', 'agent.reorderPresets'])
    expect(presets).toEqual(['team/c.yaml', A, B])
  })

  it("⇐ clears the lines at its click: a warning shown before it goes, a refused ×'s reason that comes while ⇐ waits its turn stays", async () => {
    shell.selection = [[2, ['team/c.yaml'], ['preset']]]
    const detaches = [deferred<unknown>(), deferred<unknown>()]
    answer('agent.detachPreset', () => detaches[calls('agent.detachPreset').length - 1].promise)
    answer('agent.attachPreset', { applied: ['team/c.yaml'], skipped: [], view: agentView({ presets: [A, B, 'team/c.yaml'] }) })
    await mount()
    pressRemove('a.yaml')
    pressRemove('b.yaml')
    await advance()
    detaches[0].reject(refusal('CONFLICT', 'library-unavailable'))
    await advance()
    expect(alertText().some(text => text?.startsWith('Not detached'))).toBe(true)
    fireEvent.click(within(head()).getByRole('button', { name: 'Add selected preset' }))
    expect(alertText().some(text => text?.startsWith('Not detached'))).toBe(false)
    detaches[1].reject(refusal('CONFLICT', 'library-unavailable'))
    await advance()
    expect(calls('agent.attachPreset')).toHaveLength(1)
    expect(alertText().some(text => text?.startsWith('Not detached'))).toBe(true)
  })

  it('⇐ attaches the selection as it was at its click, though it changed while an earlier edit was out', async () => {
    shell.selection = [[2, ['team/c.yaml'], ['preset']]]
    const detached = deferred<unknown>()
    answer('agent.detachPreset', () => detached.promise)
    answer('agent.attachPreset', (args: { presets: string[] }) => ({ applied: args.presets, skipped: [], view: agentView({ presets: [A, ...args.presets] }) }))
    await mount()
    pressRemove('b.yaml')
    fireEvent.click(within(head()).getByRole('button', { name: 'Add selected preset' }))
    await advance()
    // The library slot's selection changes before the × answers (a newer view state revision).
    shell.selection = [[2, ['team/d.yaml'], ['preset']]]
    const original = shell.invoke.getMockImplementation()!
    shell.invoke.mockImplementation(async (cmd, args) => {
      const value = await original(cmd, args)
      if (cmd !== 'view_states') return value
      const states = value as { revision: number; libraries: { revision: number }[]; selection: { revision: number } }
      return {
        ...states,
        revision: 2,
        libraries: states.libraries.map(row => ({ ...row, revision: 2 })),
        selection: { ...states.selection, revision: 2 },
      }
    })
    detached.resolve(agentView({ presets: [A] }))
    await advance()
    expect(calls('agent.attachPreset').map(a => (a as { presets: string[] }).presets)).toEqual([['team/c.yaml']])
  })

  it('a double press on "Built in" attaches once and leaves no warning', async () => {
    answer('agent.presets', agentView({ default_preset: false }))
    const attached = deferred<unknown>()
    answer('agent.attachPreset', () => attached.promise)
    await mount()
    fireEvent.click(within(head()).getByRole('button', { name: 'Add to Presets' }))
    const popover = screen.getByRole('dialog', { name: 'Search presets' })
    await advance()
    const pinned = within(within(popover).getByRole('group', { name: 'Built in' })).getByRole('button', { name: /^Default \(built-in\)/ })
    fireEvent.click(pinned)
    fireEvent.click(pinned)
    await advance()
    attached.resolve({ applied: ['built-in/presets/default.yaml'], skipped: [], view: agentView({ default_preset: true }) })
    await advance()
    expect(calls('agent.attachPreset')).toHaveLength(1)
    // Only the search field's hint: no add result line.
    expect(statusText()).toEqual(['Type to search'])
    expect(alertText()).toEqual([])
  })
})
