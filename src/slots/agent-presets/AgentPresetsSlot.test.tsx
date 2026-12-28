import { act, cleanup, fireEvent, render, screen, within } from '@testing-library/react'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'

const daemon = vi.hoisted(() => ({
  busCommand: vi.fn(async (_name: string, _args: unknown): Promise<unknown> => ({})),
  answers: new Map<string, unknown>(),
  libraryChanged: null as null | (() => void),
}))
vi.mock('../../api/clientFactory', () => ({
  agentClient: {
    busCommand: (name: string, args: unknown) => daemon.busCommand(name, args),
    connectionState: 'connected',
    onConnectionStateChange: () => () => {},
    onLibraryChanged: (fire: () => void) => {
      daemon.libraryChanged = fire
      return () => {
        daemon.libraryChanged = null
      }
    },
    onAgentListUpdated: () => () => {},
    onProfileListUpdated: () => () => {},
  },
}))
const shell = vi.hoisted(() => ({
  invoke: vi.fn(async (_cmd: string, _args?: unknown): Promise<unknown> => undefined),
  listeners: new Map<string, (payload: unknown) => void>(),
  collapse: { working_folder: false, presets: false },
  revision: 1,
  listenFails: false,
}))
vi.mock('@tauri-apps/api/core', () => ({ invoke: (cmd: string, args?: unknown) => shell.invoke(cmd, args) }))
vi.mock('@tauri-apps/api/event', () => ({
  listen: async (event: string, handler: (e: { payload: unknown }) => void) => {
    if (shell.listenFails) throw new Error('no ipc')
    shell.listeners.set(event, payload => handler({ payload }))
    return () => shell.listeners.delete(event)
  },
}))

globalThis.IntersectionObserver = class {
  observe() {}
  disconnect() {}
} as unknown as typeof IntersectionObserver

import { BusCommandError, OutcomeUnknownError } from '../../api/agentClient'
import type { AgentPresetsOk, PresetGetOk, ProblemRow } from '../../api/busTypes'
import { __resetRegistryForTest, register } from '../../commands/registry'
import { setLanguage } from '../../i18n'
import { ko } from '../../i18n/ko'
import { pressButton } from '../../components/ui/testing/pressButton'
import { clearLibraryQueriesForTest } from '../library/libraryQueries'
import AgentPresetsSlot from './AgentPresetsSlot'
import { resetAgentPresetsCollapseForTest } from './agentPresetsCollapse'

const AGENT = '6f1c2b8e-1d2a-4c3b-9e4f-0a1b2c3d4e5f'
const ATTACHED = 'team/review.yaml'

function agentView(over: Partial<AgentPresetsOk> = {}): AgentPresetsOk {
  return {
    agent_id: AGENT,
    name: 'reviewer',
    default_preset: true,
    presets: [ATTACHED],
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

function preset(path: string, over: Partial<PresetGetOk> = {}): PresetGetOk {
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
    ...over,
  }
}

const ATTACHED_VIEW = preset(ATTACHED, {
  instructions: [
    { path: 'team/rules.md', line: 2 },
    { path: 'team/codex-rules.md', harness: 'codex', line: 3 },
  ],
  skills: [{ path: 'team/skills/alpha', line: 4 }],
  folders: [{ path: 'D:/docs', line: 5, status: 'ok' }],
})

function answer(key: string, value: unknown) {
  daemon.answers.set(key, value)
}

const calls = (name: string) => daemon.busCommand.mock.calls.filter(([n]) => n === name)
const shellCalls = (cmd: string) => shell.invoke.mock.calls.filter(([c]) => c === cmd)

async function advance(ms = 0) {
  await act(async () => {
    await vi.advanceTimersByTimeAsync(ms)
  })
}

async function mount() {
  const rendered = render(<AgentPresetsSlot slotId="s1" agentId={AGENT} title="Presets - reviewer" />)
  await advance()
  return rendered
}

const row = (name: string) => screen.getByRole('listitem', { name })
const area = (name: 'WorkingFolder' | 'Presets') => document.querySelector<HTMLElement>(`[data-agent-area="${name}"]`)!
const folderInput = () => screen.getByRole('textbox', { name: 'Working folder path' }) as HTMLInputElement
const problemList = () => document.querySelector<HTMLElement>('[data-problem-list]')

beforeEach(() => {
  vi.useFakeTimers({ toFake: ['setTimeout', 'clearTimeout'] })
  __resetRegistryForTest()
  Element.prototype.scrollIntoView = vi.fn()
  daemon.answers.clear()
  answer('agent.presets', agentView())
  answer('agent.launchBlocks', { agent_id: AGENT, name: 'reviewer', reasons: [] })
  answer('library.status', { daemon_id: 'd', mounts: [], config: '', suggested_new: '', root_generation: 7 })
  answer(`preset.get ${ATTACHED}`, ATTACHED_VIEW)
  answer('preset.get built-in/presets/default.yaml', preset('built-in/presets/default.yaml'))
  daemon.busCommand.mockReset()
  daemon.busCommand.mockImplementation(async (name, args) => {
    const path = (args as { path?: string }).path
    const value = daemon.answers.has(`${name} ${path}`) ? daemon.answers.get(`${name} ${path}`) : daemon.answers.get(name)
    if (value === undefined) throw new Error(`unexpected ${name} ${path}`)
    if (value instanceof Error) throw value
    return typeof value === 'function' ? (value as (a: unknown) => unknown)(args) : value
  })
  shell.collapse = { working_folder: false, presets: false }
  shell.revision = 1
  shell.listenFails = false
  shell.listeners.clear()
  shell.invoke.mockReset()
  shell.invoke.mockImplementation(async (cmd, args) => {
    if (cmd === 'view_states') {
      return {
        revision: shell.revision,
        libraries: [],
        library_collapse: {},
        agent_presets: { ...shell.collapse },
        selection: { revision: shell.revision, libraries: [] },
      }
    }
    if (cmd === 'library_screen_command') {
      const { name, args: given } = args as { name: string; args: { area: string; collapsed: boolean } }
      if (name === 'slot.focusLast') return { found: true, slot_id: 'graph-slot' }
      if (name === 'libraryView.reveal') return { number: 1 }
      if (name !== 'agentPresets.setCollapse') throw new Error(`unexpected ${name}`)
      // The shell answers, then tells every window showing an agent preset slot.
      shell.collapse = { ...shell.collapse, [given.area === 'Presets' ? 'presets' : 'working_folder']: given.collapsed }
      shell.revision += 1
      const notice = { revision: shell.revision, state: { ...shell.collapse } }
      queueMicrotask(() => shell.listeners.get('agent-presets:collapse')?.(notice))
      return { ...shell.collapse }
    }
    return undefined
  })
})

afterEach(() => {
  cleanup()
  clearLibraryQueriesForTest()
  resetAgentPresetsCollapseForTest()
  vi.useRealTimers()
})

describe('AgentPresetsSlot — a claude agent', () => {
  it('is a region named by its title, holding the editor of that agent: name, backend · mode, Graph, the two areas', async () => {
    await mount()
    expect(screen.getByRole('region', { name: 'Presets - reviewer' }).getAttribute('data-focus-report')).toBe('s1')
    const editor = screen.getByRole('region', { name: 'Presets of reviewer' })
    expect(within(editor).getByRole('heading', { level: 2 }).textContent).toBe('reviewer')
    expect(editor.textContent).toContain('claude · JSON')
    expect(within(editor).getByRole('button', { name: /Graph/ })).toBeTruthy()
    expect(calls('agent.presets')).toEqual([['agent.presets', { target: AGENT }]])
    expect(calls('agent.launchBlocks')).toEqual([['agent.launchBlocks', { target: AGENT }]])
    expect(folderInput().value).toBe('D:\\work')
    expect(folderInput().readOnly).toBe(false)
  })

  it('lists built-in/presets/default.yaml first, then the attached presets in attach order — no undo, redo or Save', async () => {
    answer('agent.presets', agentView({ presets: [ATTACHED, 'team/b.yaml'] }))
    await mount()
    const rows = within(screen.getByRole('list', { name: 'Presets' })).getAllByRole('listitem')
    expect(rows.map(r => r.getAttribute('title'))).toEqual(['built-in/presets/default.yaml', ATTACHED, 'team/b.yaml'])
    // PRD R32: the built-in preset by its name, with its one-line description, both on the row itself.
    expect(rows[0].getAttribute('aria-label')).toBe('Default (built-in)')
    expect(rows[0].textContent).toContain('Default (built-in)')
    expect(rows[0].querySelector('[data-row-description]')?.textContent).toBe(
      'Engram guide, Engram messages · control channel, claude auto-update off',
    )
    expect(screen.queryByRole('button', { name: /Undo/ })).toBeNull()
    expect(screen.queryByRole('button', { name: /Redo/ })).toBeNull()
    expect(screen.queryByRole('button', { name: 'Save' })).toBeNull()
    // The slot turns every edit on: each row of the Presets area, built-in/presets/default.yaml included, carries × (AgentPresetsEdits.test.tsx).
    expect(rows.map(r => within(r).queryByRole('button', { name: /^Remove / }) !== null)).toEqual([true, true, true])
  })

  it('an expanded preset lists its rows and folder entries read-only; a row tagged for another backend is dimmed with its reason, no mark', async () => {
    await mount()
    fireEvent.click(row('review.yaml'))
    await advance()
    expect(row('rules.md').hasAttribute('data-dimmed')).toBe(false)
    expect(row('D:\\docs')).toBeTruthy()
    const dimmed = row('codex-rules.md')
    expect(dimmed.hasAttribute('data-dimmed')).toBe(true)
    expect(dimmed.querySelector('[data-row-mark]')).toBeNull()
    const reason = document.getElementById(dimmed.getAttribute('aria-describedby') ?? '')
    expect(reason?.textContent).toBe('codex only — not loaded for this agent (claude)')
    // Its reason shows on keyboard focus (and hover) as a tooltip, never in the problem list.
    act(() => dimmed.focus())
    expect(screen.getByRole('tooltip').textContent).toBe('codex only — not loaded for this agent (claude)')
    act(() => dimmed.blur())
    expect(screen.queryByRole('tooltip')).toBeNull()
    expect(problemList()).toBeNull()
  })

  it('an intended exclusion that the library cannot find is still only dimmed — no "Not found", no mark (SD24)', async () => {
    answer(`preset.get ${ATTACHED}`, {
      ...ATTACHED_VIEW,
      instructions: [{ path: 'team/codex-rules.md', harness: 'codex', line: 3, state: { code: 'not-found', args: {} } }],
    })
    await mount()
    fireEvent.click(row('review.yaml'))
    await advance()
    const dimmed = row('codex-rules.md')
    expect(dimmed.hasAttribute('data-dimmed')).toBe(true)
    expect(dimmed.textContent).not.toContain('Not found')
    expect(dimmed.querySelector('[data-row-mark], [data-row-notice]')).toBeNull()
    expect(row('review.yaml').querySelector('[data-row-inside]')).toBeNull()
  })

  it('a collapsed preset row carries the worst mark of what it holds; its problem line expands it and takes the focus there', async () => {
    const broken: ProblemRow = { kind: 'broken', item: 'team/rules.md', via: [ATTACHED], code: 'yaml-syntax', args: {} }
    answer('agent.presets', agentView({ problems: [broken] }))
    await mount()
    expect(row('review.yaml').querySelector('[data-row-inside="blocking"]')).toBeTruthy()
    fireEvent.click(within(problemList()!).getByRole('button'))
    await advance()
    expect(row('review.yaml').getAttribute('data-expanded')).toBe('true')
    expect(document.activeElement).toBe(row('rules.md'))
    expect(row('rules.md').querySelector('[data-row-mark="blocking"]')).toBeTruthy()
  })

  describe('a problem line whose row is drawn only after the person went on', () => {
    const lines = () => within(problemList()!).getAllByRole('button')
    async function pressThen(goOn: () => void): Promise<void> {
      let read!: (view: PresetGetOk) => void
      answer(`preset.get ${ATTACHED}`, () => new Promise(resolve => (read = resolve)))
      answer('agent.presets', agentView({ problems: [{ kind: 'broken', item: 'team/rules.md', via: [ATTACHED], code: 'yaml-syntax', args: {} }] }))
      await mount()
      pressButton(lines()[0])
      await advance()
      goOn()
      await advance()
      read(ATTACHED_VIEW)
      await advance()
      expect(row('rules.md')).toBeTruthy()
    }

    it('leaves the search popover opened meanwhile open, with the typed term and the focus', async () => {
      const field = () => screen.getByRole<HTMLInputElement>('searchbox')
      await pressThen(() => {
        pressButton(within(area('Presets')).getByRole('button', { name: 'Add to Presets' }))
        fireEvent.change(field(), { target: { value: 'typed' } })
      })
      expect(field().value).toBe('typed')
      expect(document.activeElement).toBe(field())
    })

    it('leaves the focus on another control of the editor', async () => {
      await pressThen(() => act(() => folderInput().focus()))
      expect(document.activeElement).toBe(folderInput())
      // The request is over: nothing jumps later.
      act(() => folderInput().blur())
      await advance()
      expect(document.activeElement).toBe(document.body)
    })

    it('takes the focus while it is still on the line', async () => {
      await pressThen(() => {})
      expect(document.activeElement).toBe(row('rules.md'))
    })
  })

  it('a not-found attached preset is a dotted "Not found" row with ⚠ "will be skipped"', async () => {
    const missing: ProblemRow = { kind: 'missing', item: 'team/gone.yaml', via: [], code: 'not-found', args: {} }
    answer('agent.presets', agentView({ presets: ['team/gone.yaml'], problems: [missing] }))
    await mount()
    const gone = row('gone.yaml')
    expect(gone.textContent).toContain('Not found')
    expect(gone.querySelector('[data-row-mark="warning"]')).toBeTruthy()
    expect(within(problemList()!).getByRole('listitem').textContent).toContain('will be skipped')
  })
})

describe('AgentPresetsSlot — a codex terminal agent', () => {
  it('shows the omission notice as one ⚠ line and ⚠ on the instruction and skill rows it names', async () => {
    const notice = {
      code: 'codex-terminal-omitted',
      args: { instructions: ['team/rules.md'], skills: ['alpha'], skill_paths: ['team/skills/alpha'] },
      text: 'daemon text',
    }
    answer('agent.presets', agentView({ harness: 'codex', mode: 'Terminal', notices: [notice] }))
    await mount()
    expect(screen.getByRole('region', { name: 'Presets of reviewer' }).textContent).toContain('codex · Terminal')
    const line = problemList()!.querySelector('[data-problem-notice]')!
    expect(line.getAttribute('data-problem-severity')).toBe('warning')
    expect(line.textContent).not.toContain('daemon text')
    // SD37: folded, the preset row holding them already carries the ⚠.
    expect(row('review.yaml').getAttribute('data-expanded')).toBe('false')
    expect(row('review.yaml').querySelector('[data-row-inside="warning"]')).toBeTruthy()
    fireEvent.click(row('review.yaml'))
    await advance()
    expect(row('rules.md').querySelector('[data-row-notice]')).toBeTruthy()
    expect(row('alpha').querySelector('[data-row-notice]')).toBeTruthy()
    // A row for every backend is no exclusion here; the codex-tagged row is loaded by a codex agent.
    expect(row('codex-rules.md').hasAttribute('data-dimmed')).toBe(false)
  })

  const codexWith = (instructions: string[], over: Partial<AgentPresetsOk> = {}) =>
    agentView({
      harness: 'codex',
      mode: 'Terminal',
      notices: [{ code: 'codex-terminal-omitted', args: { instructions, skills: [] }, text: 'x' }],
      ...over,
    })

  it("follows a change inside a preset that a library change re-reads, though the agent's answer stays the same", async () => {
    answer('agent.presets', codexWith(['team/late.md']))
    await mount()
    await advance()
    expect(calls('preset.get').map(([, a]) => (a as { path: string }).path)).toContain(ATTACHED)
    expect(row('review.yaml').querySelector('[data-row-inside]')).toBeNull()
    answer(`preset.get ${ATTACHED}`, { ...ATTACHED_VIEW, instructions: [...ATTACHED_VIEW.instructions, { path: 'team/late.md', line: 6 }] })
    act(() => daemon.libraryChanged?.())
    await advance()
    expect(row('review.yaml').querySelector('[data-row-inside="warning"]')).toBeTruthy()
  })

  it('follows a change inside a nested preset already read, under its folded ancestor', async () => {
    const INNER = 'team/inner.yaml'
    answer(`preset.get ${ATTACHED}`, { ...ATTACHED_VIEW, presets: [{ path: INNER, line: 1 }] })
    answer(`preset.get ${INNER}`, preset(INNER))
    answer('agent.presets', codexWith(['team/late.md']))
    await mount()
    await advance()
    expect(calls('preset.get').map(([, a]) => (a as { path: string }).path)).toContain(INNER)
    expect(row('review.yaml').querySelector('[data-row-inside]')).toBeNull()
    // Only the nested preset changes; the attached one and the agent's answer stay the same.
    answer(`preset.get ${INNER}`, preset(INNER, { instructions: [{ path: 'team/late.md', line: 2 }] }))
    act(() => daemon.libraryChanged?.())
    await advance()
    expect(row('review.yaml').getAttribute('data-expanded')).toBe('false')
    expect(row('review.yaml').querySelector('[data-row-inside="warning"]')).toBeTruthy()
  })

  it('a re-read keeps the ⚠ it had until its own answers land', async () => {
    answer('agent.presets', codexWith(['team/rules.md']))
    await mount()
    await advance()
    expect(row('review.yaml').querySelector('[data-row-inside="warning"]')).toBeTruthy()
    // A new agent answer lands at once; the preset reads are held back.
    answer('agent.presets', codexWith(['team/rules.md'], { cwd: 'D:/other' }))
    answer(`preset.get ${ATTACHED}`, () => new Promise(() => {}))
    answer('preset.get built-in/presets/default.yaml', () => new Promise(() => {}))
    act(() => daemon.libraryChanged?.())
    await advance()
    expect(folderInput().value).toBe('D:\\other')
    expect(row('review.yaml').querySelector('[data-row-inside="warning"]')).toBeTruthy()
  })
})

describe('AgentPresetsSlot — what the Presets area shows when it has no rows', () => {
  it('"No presets attached." when nothing is attached and the Default slot is off', async () => {
    answer('agent.presets', agentView({ default_preset: false, presets: [] }))
    await mount()
    expect(area('Presets').textContent).toContain('No presets attached.')
    expect(screen.queryByRole('list', { name: 'Presets' })).toBeNull()
  })

  it('only the built-in/presets/default.yaml row when that is all — no notice about having no user preset', async () => {
    answer('agent.presets', agentView({ presets: [] }))
    await mount()
    expect(within(screen.getByRole('list', { name: 'Presets' })).getAllByRole('listitem').map(r => r.getAttribute('title'))).toEqual([
      'built-in/presets/default.yaml',
    ])
    expect(problemList()).toBeNull()
  })

  it('an agent whose backend takes no presets says so and draws no rows', async () => {
    answer('agent.presets', agentView({ takes_presets: false, harness: 'shell', presets: [] }))
    await mount()
    expect(area('Presets').textContent).toContain('This backend takes no presets.')
    expect(screen.queryByRole('list', { name: 'Presets' })).toBeNull()
  })
})

describe('AgentPresetsSlot — the working folder', () => {
  it.each([
    ['running', 'Running — stop it to change'],
    ['conversed', 'Agent has a conversation — create a new agent'],
    ['preparing', 'Starting — wait for it to finish'],
  ])('locked %s: read-only, Browse off, the reason in a line', async (lock, words) => {
    answer('agent.presets', agentView({ workspace_lock: lock }))
    await mount()
    expect(folderInput().readOnly).toBe(true)
    expect(folderInput().getAttribute('aria-disabled')).toBe('true')
    expect(screen.getByRole('button', { name: 'Browse…' }).getAttribute('aria-disabled')).toBe('true')
    expect(area('WorkingFolder').querySelector('[data-workspace-lock]')?.textContent).toBe(words)
  })

  it('a typed folder goes out with Enter as agent.setWorkspace, then the agent is read again', async () => {
    answer('agent.setWorkspace', { agent_id: AGENT, name: 'reviewer', cwd: 'D:/next' })
    await mount()
    fireEvent.change(folderInput(), { target: { value: 'D:/next' } })
    answer('agent.presets', agentView({ cwd: 'D:/next' }))
    fireEvent.keyDown(folderInput(), { key: 'Enter' })
    await advance()
    expect(calls('agent.setWorkspace')).toEqual([['agent.setWorkspace', { target: AGENT, cwd: 'D:/next' }]])
    expect(calls('agent.presets')).toHaveLength(2)
    expect(folderInput().value).toBe('D:\\next')
  })

  it('Browse… sends the picked folder; a cancelled pick sends nothing', async () => {
    answer('agent.setWorkspace', { agent_id: AGENT, name: 'reviewer', cwd: 'E:/picked' })
    await mount()
    shell.invoke.mockImplementationOnce(async () => null)
    fireEvent.click(screen.getByRole('button', { name: 'Browse…' }))
    await advance()
    expect(calls('agent.setWorkspace')).toHaveLength(0)
    shell.invoke.mockImplementationOnce(async () => 'E:/picked')
    fireEvent.click(screen.getByRole('button', { name: 'Browse…' }))
    await advance()
    expect(shellCalls('os_pick_folder')).toEqual([
      ['os_pick_folder', { title: 'Select the working folder' }],
      ['os_pick_folder', { title: 'Select the working folder' }],
    ])
    expect(calls('agent.setWorkspace')).toEqual([['agent.setWorkspace', { target: AGENT, cwd: 'E:/picked' }]])
  })

  it.each([
    [{ code: 'workspace-locked', args: { reason: 'changing' } }, 'Changing the folder…'],
    [{ code: 'workspace-not-found', args: { cwd: 'Z:/slow', why: 'timeout' } }, 'Folder did not answer in time — Z:/slow'],
    [{ code: 'workspace-not-found', args: { cwd: 'Z:/gone', why: 'missing' } }, 'Folder not found — Z:/gone (missing)'],
    [{ code: 'workspace-not-found', args: { cwd: 'rel', why: 'not absolute' } }, 'Folder not found — rel (not an absolute path)'],
    [{ code: 'workspace-not-found', args: { cwd: 'Z:/x', why: 'Access is denied. (os error 5)' } }, 'Folder not found — Z:/x (Access is denied. (os error 5))'],
  ])('a refusal %j shows at the field, as its error only when it is about the folder in it', async (refusal, words) => {
    answer('agent.setWorkspace', new BusCommandError({ code: 'CONFLICT', message: 'refused', args: refusal }))
    await mount()
    fireEvent.change(folderInput(), { target: { value: 'Z:/x' } })
    fireEvent.keyDown(folderInput(), { key: 'Enter' })
    await advance()
    const line = within(area('WorkingFolder')).getByRole('alert')
    expect(line.textContent).toBe(words)
    // A folder that did not answer in time may be fine.
    const ofText = 'why' in refusal.args && refusal.args.why !== 'timeout'
    expect(folderInput().getAttribute('aria-invalid')).toBe(ofText ? 'true' : null)
    expect(folderInput().getAttribute('aria-describedby')).toBe(ofText ? line.id : null)
  })

  it.each([
    ['edited', () => fireEvent.change(folderInput(), { target: { value: 'Z:/y' } })],
    ['given up with Esc', () => fireEvent.keyDown(folderInput(), { key: 'Escape' })],
  ])('the error of a refused folder goes when that text is %s', async (_what, act) => {
    const refusal = { code: 'workspace-not-found', args: { cwd: 'Z:/x', why: 'missing' } }
    answer('agent.setWorkspace', new BusCommandError({ code: 'CONFLICT', message: 'refused', args: refusal }))
    await mount()
    fireEvent.change(folderInput(), { target: { value: 'Z:/x' } })
    fireEvent.keyDown(folderInput(), { key: 'Enter' })
    await advance()
    expect(folderInput().getAttribute('aria-invalid')).toBe('true')
    act()
    expect(within(area('WorkingFolder')).queryByRole('alert')).toBeNull()
    expect(folderInput().getAttribute('aria-invalid')).toBeNull()
  })

  it("a refusal that lands after Esc is not the stored folder's error", async () => {
    let refuse: (e: unknown) => void = () => {}
    answer('agent.setWorkspace', () => new Promise((_, reject) => (refuse = reject)))
    await mount()
    fireEvent.change(folderInput(), { target: { value: 'Z:/x' } })
    fireEvent.keyDown(folderInput(), { key: 'Enter' })
    await advance()
    fireEvent.keyDown(folderInput(), { key: 'Escape' })
    refuse(new BusCommandError({ code: 'CONFLICT', message: 'refused', args: { code: 'workspace-not-found', args: { cwd: 'Z:/x', why: 'missing' } } }))
    await advance()
    expect(within(area('WorkingFolder')).getByRole('alert').textContent).toBe('Folder not found — Z:/x (missing)')
    expect(folderInput().getAttribute('aria-invalid')).toBeNull()
  })

  it('a change that got no answer says it may have been made, not "Not changed"', async () => {
    answer('agent.setWorkspace', new OutcomeUnknownError('connection lost'))
    await mount()
    fireEvent.change(folderInput(), { target: { value: 'D:/next' } })
    fireEvent.keyDown(folderInput(), { key: 'Enter' })
    await advance()
    expect(within(area('WorkingFolder')).getByRole('alert').textContent).toBe('Engram did not answer in time. The setting may have been changed.')
    expect(folderInput().getAttribute('aria-invalid')).toBeNull()
  })
})

describe('AgentPresetsSlot — the launch check rows in the problem list', () => {
  it('adds the working-folder and command-line rows of agent.launchBlocks — not its preset rows, which agent.presets carries', async () => {
    const broken: ProblemRow = { kind: 'broken', item: 'team/rules.md', via: [ATTACHED], code: 'yaml-syntax', args: {} }
    answer('agent.presets', agentView({ problems: [broken] }))
    answer('agent.launchBlocks', {
      agent_id: AGENT,
      name: 'reviewer',
      reasons: [
        broken,
        { kind: 'broken', item: 'working-folder:D:/work', via: [], code: 'codex-working-folder-unsafe', args: {} },
        { kind: 'broken', item: 'command-line:claude', via: [], code: 'command-line-too-long', args: { needed: 40000, limit: 32000 } },
      ],
    })
    await mount()
    const lines = within(problemList()!).getAllByRole('listitem')
    expect(lines).toHaveLength(3)
    expect(lines.map(l => l.getAttribute('data-problem-severity'))).toEqual(['blocking', 'blocking', 'blocking'])
    // The command-line row names no place to go; the working-folder row goes to the field.
    expect(within(lines[2]).queryByRole('button')).toBeNull()
    fireEvent.click(within(lines[1]).getByRole('button'))
    await advance()
    expect(document.activeElement).toBe(folderInput())
  })
})

describe('AgentPresetsSlot — the area fold', () => {
  it('draws the shared fold the shell holds and writes a press through agentPresets.setCollapse, following its notice', async () => {
    shell.collapse = { working_folder: false, presets: true }
    await mount()
    const head = within(area('Presets')).getByRole('button', { name: 'Presets' })
    expect(head.getAttribute('aria-expanded')).toBe('false')
    expect(screen.queryByRole('list', { name: 'Presets' })).toBeNull()
    fireEvent.click(head)
    expect(shellCalls('library_screen_command')).toEqual([
      ['library_screen_command', { name: 'agentPresets.setCollapse', args: { area: 'Presets', collapsed: false } }],
    ])
    await advance()
    expect(head.getAttribute('aria-expanded')).toBe('true')
    expect(screen.getByRole('list', { name: 'Presets' })).toBeTruthy()
    fireEvent.click(within(area('WorkingFolder')).getByRole('button', { name: 'Working folder' }))
    await advance()
    expect(screen.queryByRole('textbox', { name: 'Working folder path' })).toBeNull()
  })

  it('opens nothing on its own when the write fails — the head keeps the shell state and says why', async () => {
    await mount()
    shell.invoke.mockImplementationOnce(async () => {
      throw { code: 'CONFLICT', message: 'full', retry: 'never' }
    })
    fireEvent.click(within(area('Presets')).getByRole('button', { name: 'Presets' }))
    await advance()
    expect(within(area('Presets')).getByRole('button', { name: 'Presets' }).getAttribute('aria-expanded')).toBe('true')
    expect(screen.getByText(/^The area could not be folded: /)).toBeTruthy()
  })

  it('says which way the refused press went, in Korean too: opening a folded area, folding an open one', async () => {
    setLanguage('ko')
    try {
      shell.collapse = { working_folder: false, presets: true }
      await mount()
      const refuse = () =>
        shell.invoke.mockImplementationOnce(async () => {
          throw { code: 'CONFLICT', message: 'full', retry: 'never' }
        })
      refuse()
      fireEvent.click(area('Presets').querySelector<HTMLElement>('[aria-expanded="false"]')!)
      await advance()
      expect(screen.getByText((text) => text.startsWith(ko.agentPresets.openFailed.split('{why}')[0]))).toBeTruthy()
      refuse()
      fireEvent.click(area('WorkingFolder').querySelector<HTMLElement>('[aria-expanded="true"]')!)
      await advance()
      expect(screen.getByText((text) => text.startsWith(ko.agentPresets.collapseFailed.split('{why}')[0]))).toBeTruthy()
    } finally {
      setLanguage('en')
    }
  })
})

describe('AgentPresetsSlot — the Graph button and the re-fetch causes', () => {
  it('Graph shows the agent in the reference graph (referenceGraph.show {agent})', async () => {
    const graphShow = vi.fn(async (_args: unknown) => ({}))
    register({ id: 'referenceGraph.show', title: () => 'show', category: 'referenceGraph', run: args => graphShow(args) })
    await mount()
    fireEvent.click(screen.getByRole('button', { name: /Graph/ }))
    await advance()
    expect(graphShow.mock.calls).toEqual([[{ agent: AGENT }]])
    // The person's press also brings the viewer forward (`showInReferenceGraph`), and nothing went wrong.
    expect(shellCalls('library_screen_command')).toEqual([
      ['library_screen_command', { name: 'slot.focusLast', args: { kind: 'ReferenceGraph' } }],
    ])
    expect(screen.queryByText(/could not be shown in the reference graph/)).toBeNull()
  })

  it('a library change reads the agent again', async () => {
    await mount()
    act(() => daemon.libraryChanged?.())
    await advance()
    expect(calls('agent.presets')).toHaveLength(2)
    expect(calls('agent.launchBlocks')).toHaveLength(2)
  })
})

describe('AgentPresetsSlot — the detail card and the selection', () => {
  const origRect = HTMLElement.prototype.getBoundingClientRect
  const origInner = { w: window.innerWidth, h: window.innerHeight }
  afterEach(() => {
    HTMLElement.prototype.getBoundingClientRect = origRect
    Object.defineProperty(window, 'innerWidth', { configurable: true, value: origInner.w })
    Object.defineProperty(window, 'innerHeight', { configurable: true, value: origInner.h })
  })

  /** The slot at `slotLeft` (`slotWidth` wide, from 0 to 700), the editor inset in it — the card must follow the slot, not the editor. */
  function layout(slotLeft: number, slotWidth: number) {
    Object.defineProperty(window, 'innerWidth', { configurable: true, value: 1000 })
    Object.defineProperty(window, 'innerHeight', { configurable: true, value: 800 })
    HTMLElement.prototype.getBoundingClientRect = function (this: HTMLElement) {
      const r = (left: number, top: number, width: number, height: number) =>
        ({ left, top, width, height, right: left + width, bottom: top + height, x: left, y: top, toJSON() {} }) as DOMRect
      if (this.hasAttribute('data-agent-presets-slot')) return r(slotLeft, 0, slotWidth, 700)
      if (this.getAttribute('data-focus-scope') === 'preset-editor' && this.getAttribute('role') === 'region') {
        return r(slotLeft + 4, 30, slotWidth - 8, 500)
      }
      if (this.hasAttribute('data-detail-card')) return r(0, 0, 360, 120)
      return r(0, 0, 0, 0)
    }
  }

  async function openCard() {
    await mount()
    fireEvent.click(row('review.yaml'))
    await advance()
    fireEvent.click(row('rules.md'))
    await advance()
    return document.querySelector<HTMLElement>('[data-detail-card]')!.style
  }

  it("attaches outside the slot's right edge, from the slot's top at the slot's full height", async () => {
    answer('library.read', new Error('not read here'))
    // Room on both sides: the right one is taken.
    layout(400, 200)
    const style = await openCard()
    expect([style.left, style.top, style.height]).toEqual(['600px', '0px', '700px'])
  })

  it("flips to the left of the slot at the window's right edge", async () => {
    answer('library.read', new Error('not read here'))
    layout(600, 300)
    expect((await openCard()).left).toBe('240px')
  })

  it('↑ / ↓ never step onto a hidden row', async () => {
    answer('library.read', new Error('not read here'))
    await openCard()
    row('codex-rules.md').hidden = true
    act(() => row('rules.md').focus())
    fireEvent.keyDown(row('rules.md'), { key: 'ArrowDown' })
    await advance()
    expect(document.querySelector('[data-detail-card]')?.getAttribute('aria-label')).toContain('alpha')
  })

  it('a press on empty space in the slot clears the selected row; a press outside the slot keeps it (PRD L186 · L203)', async () => {
    await mount()
    fireEvent.click(row('review.yaml'))
    expect(row('review.yaml').hasAttribute('data-selected')).toBe(true)
    fireEvent.mouseDown(document.body)
    expect(row('review.yaml').hasAttribute('data-selected')).toBe(true)
    fireEvent.mouseDown(screen.getByRole('region', { name: 'Presets - reviewer' }))
    expect(row('review.yaml').hasAttribute('data-selected')).toBe(false)
  })
})

describe('AgentPresetsSlot — a double-click goes to the library through the find-and-focus', () => {
  const reveals = () =>
    shellCalls('library_screen_command')
      .map(([, a]) => a as { name: string; args: unknown })
      .filter(a => a.name === 'libraryView.reveal')
      .map(a => a.args)

  it('an item row: libraryView.reveal {path} with no number', async () => {
    await mount()
    fireEvent.click(row('review.yaml'))
    await advance()
    fireEvent.doubleClick(row('rules.md'))
    await advance()
    expect(reveals()).toEqual([{ path: 'team/rules.md' }])
    expect(screen.queryByText(/could not be shown in the library/)).toBeNull()
  })

  it('a folder entry, and an item that is not found, go to the preset that holds them', async () => {
    answer(`preset.get ${ATTACHED}`, {
      ...ATTACHED_VIEW,
      instructions: [{ path: 'team/gone.md', line: 2, state: { code: 'not-found', args: {} } }],
    })
    await mount()
    fireEvent.click(row('review.yaml'))
    await advance()
    fireEvent.doubleClick(row('D:\\docs'))
    fireEvent.doubleClick(row('gone.md'))
    await advance()
    expect(reveals()).toEqual([{ path: ATTACHED }, { path: ATTACHED }])
  })

  it('a nested preset that is not found goes to the preset that holds it', async () => {
    answer(`preset.get ${ATTACHED}`, {
      ...ATTACHED_VIEW,
      presets: [{ path: 'team/gone.yaml', line: 1, state: { code: 'not-found', args: {} } }],
    })
    await mount()
    fireEvent.click(row('review.yaml'))
    await advance()
    expect(row('gone.yaml').textContent).toContain('Not found')
    fireEvent.doubleClick(row('gone.yaml'))
    await advance()
    expect(reveals()).toEqual([{ path: ATTACHED }])
  })
})

describe('AgentPresetsSlot — folding keeps what an area holds', () => {
  const sendFold = (state: { working_folder: boolean; presets: boolean }) => {
    shell.revision += 1
    shell.collapse = state
    act(() => shell.listeners.get('agent-presets:collapse')?.({ revision: shell.revision, state }))
  }

  it("Esc on a row's menu whose row a fold from elsewhere hid hands the focus to the editor, not <body>", async () => {
    await mount()
    fireEvent.click(row('review.yaml'))
    await advance()
    const opener = row('rules.md')
    opener.focus()
    fireEvent.keyDown(opener, { key: 'F10', shiftKey: true })
    // The menu takes the focus one frame after it opens.
    await act(async () => {
      await new Promise(resolve => requestAnimationFrame(() => resolve(null)))
    })
    expect(document.activeElement?.getAttribute('role')).toBe('menu')
    sendFold({ working_folder: false, presets: true })
    // jsdom lays nothing out, so the hidden row would still take the focus; a browser does not focus an element it does not render.
    opener.focus = () => {}
    fireEvent.keyDown(document.activeElement!, { key: 'Escape' })
    expect(screen.queryByRole('menu')).toBeNull()
    expect(document.activeElement).toBe(screen.getByRole('region', { name: 'Presets of reviewer' }))
  })

  it('a "could not redraw" line goes when a late notice draws the area as asked', async () => {
    const error = vi.spyOn(console, 'error').mockImplementation(() => {})
    await mount()
    const answerShell = shell.invoke.getMockImplementation()!
    // The shell takes the fold, but its notice went out before this window's listener took hold; the read after it fails.
    shell.invoke.mockImplementation(async (cmd, args) => {
      if (cmd === 'view_states') throw new Error('no read')
      if (cmd === 'library_screen_command') return { working_folder: false, presets: true }
      return answerShell(cmd, args)
    })
    fireEvent.click(within(area('Presets')).getByRole('button', { name: 'Presets' }))
    await advance()
    expect(screen.getByText('Folded, but this window could not redraw it: no read')).toBeTruthy()
    sendFold({ working_folder: false, presets: true })
    expect(within(area('Presets')).getByRole('button', { name: 'Presets' }).getAttribute('aria-expanded')).toBe('false')
    expect(screen.queryByText(/could not redraw/)).toBeNull()
    error.mockRestore()
  })

  it('a fold from elsewhere keeps the typed folder and moves the focus from the field to the area head', async () => {
    await mount()
    act(() => folderInput().focus())
    fireEvent.change(folderInput(), { target: { value: 'D:/half-typed' } })
    sendFold({ working_folder: true, presets: false })
    const head = within(area('WorkingFolder')).getByRole('button', { name: 'Working folder' })
    expect(document.activeElement).toBe(head)
    sendFold({ working_folder: false, presets: false })
    expect(folderInput().value).toBe('D:/half-typed')
  })

  it("a fold from elsewhere closes the card of a row it hides; the focus in the card goes to the area's head", async () => {
    answer('library.read', new Error('not read here'))
    await mount()
    fireEvent.click(row('review.yaml'))
    await advance()
    fireEvent.click(row('rules.md'))
    await advance()
    const card = document.querySelector<HTMLElement>('[data-detail-card]')!
    act(() => card.focus())
    sendFold({ working_folder: false, presets: true })
    await advance()
    expect(document.querySelector('[data-detail-card]')).toBeNull()
    expect(document.activeElement).toBe(within(area('Presets')).getByRole('button', { name: 'Presets' }))
  })

  it('a refusal that lands while the area is folded is there when it opens', async () => {
    let refuse: (e: unknown) => void = () => {}
    answer('agent.setWorkspace', () => new Promise((_, reject) => (refuse = reject)))
    await mount()
    fireEvent.change(folderInput(), { target: { value: 'Z:/slow' } })
    fireEvent.keyDown(folderInput(), { key: 'Enter' })
    sendFold({ working_folder: true, presets: false })
    refuse(new BusCommandError({ code: 'CONFLICT', message: 'x', args: { code: 'workspace-locked', args: { reason: 'running' } } }))
    await advance()
    sendFold({ working_folder: false, presets: false })
    expect(within(area('WorkingFolder')).getByRole('alert').textContent).toBe('Running — stop it to change')
  })

  it('a problem line in a folded area waits for the area to open; a failed open drops it', async () => {
    const broken: ProblemRow = { kind: 'broken', item: 'team/rules.md', via: [ATTACHED], code: 'yaml-syntax', args: {} }
    answer('agent.presets', agentView({ problems: [broken] }))
    shell.collapse = { working_folder: false, presets: true }
    await mount()
    shell.invoke.mockImplementationOnce(async () => {
      throw { code: 'CONFLICT', message: 'full', retry: 'never' }
    })
    fireEvent.click(within(problemList()!).getByRole('button'))
    await advance()
    expect(screen.getByText(/^The area could not be opened: /)).toBeTruthy()
    // Opened later by another hand: nothing jumps.
    sendFold({ working_folder: false, presets: false })
    await advance()
    expect(row('review.yaml').getAttribute('data-expanded')).toBe('false')
    // Pressed again, the write goes through and the row takes the focus once the area is open.
    sendFold({ working_folder: false, presets: true })
    fireEvent.click(within(problemList()!).getByRole('button'))
    await advance()
    await advance()
    expect(row('review.yaml').getAttribute('data-expanded')).toBe('true')
    expect(document.activeElement).toBe(row('rules.md'))
  })

  it('a working-folder line whose area opens after the person went on leaves the search popover open and the focus in it', async () => {
    answer('agent.launchBlocks', { agent_id: AGENT, name: 'reviewer', reasons: [{ kind: 'missing', item: 'working-folder:D:/work', via: [], code: 'workspace-not-found', args: { cwd: 'D:/work', why: 'missing' } }] })
    shell.collapse = { working_folder: true, presets: false }
    let opened!: () => void
    const answerShell = shell.invoke.getMockImplementation()!
    shell.invoke.mockImplementation(async (cmd, args) => {
      if (cmd === 'library_screen_command') await new Promise<void>(resolve => (opened = resolve))
      return answerShell(cmd, args)
    })
    await mount()
    const line = within(problemList()!).getByRole('button')
    const pressLine = async () => {
      pressButton(line)
      await advance()
    }
    await pressLine()
    pressButton(within(area('Presets')).getByRole('button', { name: 'Add to Presets' }))
    const field = screen.getByRole<HTMLInputElement>('searchbox')
    fireEvent.change(field, { target: { value: 'typed' } })
    opened()
    await advance()
    await advance()
    expect(folderInput().closest('[hidden]')).toBeNull()
    expect(field.isConnected).toBe(true)
    expect(document.activeElement).toBe(field)
    // The same line takes the focus to the field when nothing came between.
    fireEvent.keyDown(field, { key: 'Escape' })
    await pressLine()
    expect(document.activeElement).toBe(folderInput())
  })

  it('a problem line in a folded area whose open can be followed neither by a listener nor by a read says why', async () => {
    const error = vi.spyOn(console, 'error').mockImplementation(() => {})
    const broken: ProblemRow = { kind: 'broken', item: 'team/rules.md', via: [ATTACHED], code: 'yaml-syntax', args: {} }
    answer('agent.presets', agentView({ problems: [broken] }))
    shell.listenFails = true
    await mount()
    // No listener: the read after the write draws the fold.
    fireEvent.click(within(area('Presets')).getByRole('button', { name: 'Presets' }))
    await advance()
    expect(within(area('Presets')).getByRole('button', { name: 'Presets' }).getAttribute('aria-expanded')).toBe('false')
    const answerShell = shell.invoke.getMockImplementation()!
    shell.invoke.mockImplementation(async (cmd, args) => (cmd === 'view_states' ? Promise.reject(new Error('no read')) : answerShell(cmd, args)))
    fireEvent.click(within(problemList()!).getByRole('button'))
    await advance()
    expect(shellCalls('library_screen_command').slice(-1)[0]).toEqual([
      'library_screen_command',
      { name: 'agentPresets.setCollapse', args: { area: 'Presets', collapsed: false } },
    ])
    expect(screen.getByText('Opened, but this window could not redraw it: no read')).toBeTruthy()
    error.mockRestore()
  })
})

describe('AgentPresetsSlot — the working folder field', () => {
  const browse = () => screen.getByRole('button', { name: 'Browse…' })

  it('Esc reverts the typed folder and goes no further', async () => {
    await mount()
    fireEvent.click(row('review.yaml'))
    fireEvent.change(folderInput(), { target: { value: 'D:/other' } })
    const esc = new KeyboardEvent('keydown', { key: 'Escape', bubbles: true, cancelable: true })
    const outer = vi.fn()
    document.addEventListener('keydown', outer)
    act(() => {
      folderInput().dispatchEvent(esc)
    })
    document.removeEventListener('keydown', outer)
    expect(folderInput().value).toBe('D:\\work')
    expect(outer).not.toHaveBeenCalled()
    // The editor's Esc (clear the selection) did not run either.
    expect(row('review.yaml').hasAttribute('data-selected')).toBe(true)
  })

  it('after [Apply] goes through, the focus is on the field', async () => {
    answer('agent.setWorkspace', { agent_id: AGENT, name: 'reviewer', cwd: 'D:/next' })
    await mount()
    fireEvent.change(folderInput(), { target: { value: 'D:/next' } })
    const apply = screen.getByRole('button', { name: 'Apply' })
    act(() => apply.focus())
    fireEvent.click(apply)
    await advance()
    expect(document.activeElement).toBe(folderInput())
  })

  it('while a change is out: a pending line, Apply · Browse… marked disabled, Enter sends nothing more', async () => {
    let done: (v: unknown) => void = () => {}
    answer('agent.setWorkspace', () => new Promise(resolve => (done = resolve)))
    await mount()
    fireEvent.change(folderInput(), { target: { value: 'D:/next' } })
    fireEvent.keyDown(folderInput(), { key: 'Enter' })
    await advance()
    expect(area('WorkingFolder').querySelector('[data-workspace-busy]')?.textContent).toBe('Changing the folder…')
    expect(screen.getByRole('button', { name: 'Apply' }).getAttribute('aria-disabled')).toBe('true')
    expect(browse().getAttribute('aria-disabled')).toBe('true')
    fireEvent.keyDown(folderInput(), { key: 'Enter' })
    fireEvent.click(browse())
    expect(calls('agent.setWorkspace')).toHaveLength(1)
    expect(shellCalls('os_pick_folder')).toHaveLength(0)
    done({ agent_id: AGENT, name: 'reviewer', cwd: 'D:/next' })
    await advance()
    expect(area('WorkingFolder').querySelector('[data-workspace-busy]')).toBeNull()
  })

  it('a pick that lands while a change is out waits in the field instead of being dropped', async () => {
    let done: (v: unknown) => void = () => {}
    let picked: (v: string) => void = () => {}
    await mount()
    shell.invoke.mockImplementationOnce(async () => new Promise<string>(resolve => (picked = resolve)))
    fireEvent.click(browse())
    // A typed change goes out while the picker is still open.
    answer('agent.setWorkspace', () => new Promise(resolve => (done = resolve)))
    fireEvent.change(folderInput(), { target: { value: 'D:/typed' } })
    fireEvent.keyDown(folderInput(), { key: 'Enter' })
    await advance()
    picked('E:/picked')
    await advance()
    expect(calls('agent.setWorkspace')).toHaveLength(1)
    expect(folderInput().value).toBe('E:/picked')
    done({ agent_id: AGENT, name: 'reviewer', cwd: 'D:/typed' })
    await advance()
    // The change that was out is done; the pick, which it did not send, is still there for [Apply].
    expect(folderInput().value).toBe('E:/picked')
    expect(screen.getByRole('button', { name: 'Apply' }).getAttribute('aria-disabled')).toBeNull()
  })

  it('an idle Browse… replaces a folder typed but not sent, and the field clears once the pick is saved', async () => {
    answer('agent.setWorkspace', { agent_id: AGENT, name: 'reviewer', cwd: 'E:/picked' })
    await mount()
    fireEvent.change(folderInput(), { target: { value: 'D:/draft' } })
    answer('agent.presets', agentView({ cwd: 'E:/picked' }))
    shell.invoke.mockImplementationOnce(async () => 'E:/picked')
    fireEvent.click(browse())
    await advance()
    expect(calls('agent.setWorkspace')).toEqual([['agent.setWorkspace', { target: AGENT, cwd: 'E:/picked' }]])
    expect(folderInput().value).toBe('E:\\picked')
    // Not a draft any more: the field shows the stored folder, no [Apply].
    expect(screen.queryByRole('button', { name: 'Apply' })).toBeNull()
  })

  it('a picker that did not open says so at the field', async () => {
    await mount()
    shell.invoke.mockImplementationOnce(async () => {
      throw new Error('no dialog')
    })
    fireEvent.click(browse())
    await advance()
    expect(within(area('WorkingFolder')).getByRole('alert').textContent).toBe('The folder picker did not open: no dialog')
    expect(folderInput().getAttribute('aria-invalid')).toBeNull()
  })
})
