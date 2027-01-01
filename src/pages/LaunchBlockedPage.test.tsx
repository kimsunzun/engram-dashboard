import { act, cleanup, fireEvent, render, screen, within } from '@testing-library/react'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'

const daemon = vi.hoisted(() => ({
  busCommand: vi.fn(async (_name: string, _args: unknown): Promise<unknown> => ({})),
  answers: new Map<string, unknown>(),
  attach: vi.fn(async () => {}),
}))
vi.mock('../api/clientFactory', () => ({
  agentClient: {
    busCommand: (name: string, args: unknown) => daemon.busCommand(name, args),
    connectionState: 'connected',
    onConnectionStateChange: () => () => {},
    onLibraryChanged: () => () => {},
    onAgentListUpdated: () => () => {},
    onProfileListUpdated: () => () => {},
  },
  attachDaemonAtBoot: () => daemon.attach(),
}))

// Models Tauri's targets: a listener registered with `target` hears only emits to that label; one without hears every emit.
const LABEL = 'light-0a1b2c3d-1'
const shell = vi.hoisted(() => ({
  invoke: vi.fn(async (_cmd: string, _args?: unknown): Promise<unknown> => undefined),
  listeners: [] as { event: string; target?: string; handler: (e: { payload: unknown }) => void }[],
}))
vi.mock('@tauri-apps/api/core', () => ({ invoke: (cmd: string, args?: unknown) => shell.invoke(cmd, args) }))
vi.mock('@tauri-apps/api/event', () => ({
  listen: async (event: string, handler: (e: { payload: unknown }) => void, options?: { target?: string }) => {
    const entry = { event, target: options?.target, handler }
    shell.listeners.push(entry)
    return () => {
      shell.listeners.splice(shell.listeners.indexOf(entry), 1)
    }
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
import { PROBLEM_LIST_MAX_HEIGHT } from '../components/preset/ProblemList'
import { SEARCH_DELAY_MS } from '../components/preset/SearchList'
import { setLanguage } from '../i18n'
import { resetAgentPresetsCollapseForTest } from '../slots/agent-presets/agentPresetsCollapse'
import { clearLibraryQueriesForTest, invalidateLibrary } from '../slots/library/libraryQueries'
import LightWindowPage from './LightWindowPage'

const AGENT = 'bbbbbbbb-0000-4000-8000-000000000002'
const OTHER = 'cccccccc-0000-4000-8000-000000000003'
const ATTACHED = 'team/review.yaml'

const view = {
  revision: 1,
  agent_id: AGENT,
  agent_name: 'reviewer',
  reasons: [
    { kind: 'broken', item: 'team/review.yaml', via: [], code: 'yaml-syntax', args: {}, line: 3 },
    { kind: 'broken', item: 'team/x.md', via: [], code: 'from-a-newer-daemon', args: {} },
  ] as unknown[],
}
const REASON_LINES = ['team/review.yaml (line 3): YAML syntax error', 'team/x.md: refused (from-a-newer-daemon)']

function agentView(id: string, name: string): AgentPresetsOk {
  return {
    agent_id: id,
    name,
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
  }
}

const ATTACHED_VIEW: PresetGetOk = {
  path: ATTACHED,
  rev: 'r1',
  presets: [],
  instructions: [{ path: 'team/rules.md', line: 2 }],
  skills: [],
  hooks: [],
  settings: [],
  folders: [],
  conflicts: [],
  problems: [],
  notices: [],
  agents: 1,
}

/** What the shell says the window is. */
const LIGHT_VIEW = { key: { kind: 'launch-blocked', agent: AGENT }, name: 'reviewer', closing: null, activated: true }

function emitTo(label: string, payload: unknown, event = 'launch-blocked:updated'): void {
  for (const l of shell.listeners.filter(l => l.event === event && (l.target === undefined || l.target === label))) {
    l.handler({ payload })
  }
}

const calls = (name: string) => daemon.busCommand.mock.calls.filter(([n]) => n === name)
const shellCalls = (cmd: string) => shell.invoke.mock.calls.filter(([c]) => c === cmd)
const row = (name: string) => screen.getByRole('listitem', { name })
const editor = () => document.querySelector<HTMLElement>('[data-agent-target]')
const shellReasons = () =>
  [...document.querySelectorAll('[data-launch-blocked-reasons] li')].map(li => li.textContent)

async function advance(ms = 0) {
  await act(async () => {
    await vi.advanceTimersByTimeAsync(ms)
  })
}

async function mount() {
  const rendered = render(<LightWindowPage />)
  await advance()
  return rendered
}

beforeEach(() => {
  vi.useFakeTimers({ toFake: ['setTimeout', 'clearTimeout'] })
  __resetRegistryForTest()
  Element.prototype.scrollIntoView = vi.fn()
  firstPaint.mockReset()
  daemon.attach.mockReset()
  daemon.attach.mockImplementation(async () => {})
  daemon.answers.clear()
  daemon.answers.set(`agent.presets ${AGENT}`, agentView(AGENT, 'reviewer'))
  daemon.answers.set(`agent.presets ${OTHER}`, agentView(OTHER, 'other'))
  daemon.answers.set('agent.launchBlocks', { agent_id: AGENT, name: 'reviewer', reasons: [] })
  daemon.answers.set('library.status', { daemon_id: 'd', mounts: [], config: '', suggested_new: '', root_generation: 7 })
  daemon.answers.set(`preset.get ${ATTACHED}`, ATTACHED_VIEW)
  daemon.busCommand.mockReset()
  daemon.busCommand.mockImplementation(async (name, args) => {
    const { path, target } = args as { path?: string; target?: string }
    const key = [`${name} ${path}`, `${name} ${target}`, name].find(k => daemon.answers.has(k))
    if (key === undefined) throw new Error(`unexpected ${name}`)
    return daemon.answers.get(key)
  })
  shell.listeners.length = 0
  shell.invoke.mockReset()
  shell.invoke.mockImplementation(async (cmd, args) => {
    if (cmd === 'light_window_view') return LIGHT_VIEW
    if (cmd === 'launch_blocked_view') return view
    if (cmd === 'view_states') {
      return {
        revision: 1,
        libraries: [],
        library_collapse: {},
        agent_presets: { working_folder: false, presets: false },
        selection: { revision: 1, libraries: [] },
      }
    }
    if (cmd === 'library_screen_command') {
      const { name } = args as { name: string }
      if (name === 'libraryView.reveal') return { number: 1 }
      throw new Error(`unexpected ${name}`)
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

describe('LaunchBlockedPage — boot', () => {
  it("attaches to the daemon before the editor reads, then shows the agent's editor; reports its first paint once the agent is known", async () => {
    let attached: () => void = () => {}
    daemon.attach.mockImplementation(() => new Promise<void>(resolve => (attached = resolve)))
    let viewReply: (v: unknown) => void = () => {}
    shell.invoke.mockImplementation(async (cmd: string) =>
      cmd === 'light_window_view'
        ? LIGHT_VIEW
        : cmd === 'launch_blocked_view'
          ? new Promise(resolve => (viewReply = resolve))
          : undefined,
    )
    await mount()
    expect(daemon.attach).toHaveBeenCalled()
    // The shell shows the window at its first paint: not before the agent is known.
    expect(firstPaint).not.toHaveBeenCalled()
    await act(async () => viewReply(view))
    await advance()
    // T-237: the first paint is reported from an effect — asserted after the render settled, not right after an element showed.
    expect(firstPaint).toHaveBeenCalledWith(null)
    expect(editor()).toBeNull()
    expect(calls('agent.presets')).toEqual([])
    // Before the link is tried, the shell's rows stand in.
    expect(shellReasons()).toEqual(REASON_LINES)
    await act(async () => attached())
    await advance()
    expect(editor()?.getAttribute('data-agent-target')).toBe(AGENT)
    expect(shellReasons()).toEqual([])
    expect(screen.getByRole('region', { name: 'Presets of reviewer' })).toBeTruthy()
    expect(calls('agent.presets')).toEqual([['agent.presets', { target: AGENT }]])
    expect(calls('agent.launchBlocks')).toEqual([['agent.launchBlocks', { target: AGENT }]])
    expect(screen.getByRole('heading', { level: 1 }).textContent).toBe('Presets - reviewer')
    // ADR-0610
    expect(screen.queryByTestId('compact-title-icon')).toBeNull()
  })

  it('says so when its view cannot be read, shows no editor and still reports its first paint', async () => {
    shell.invoke.mockImplementation(async (cmd: string) => {
      if (cmd === 'light_window_view') return LIGHT_VIEW
      if (cmd === 'launch_blocked_view') throw new Error('not a block window')
      return undefined
    })
    vi.spyOn(console, 'warn').mockImplementation(() => {})
    await mount()
    expect(screen.getByRole('alert').textContent).toBe('Could not read why the launch was blocked.')
    expect(editor()).toBeNull()
    expect(firstPaint).toHaveBeenCalledWith(null)
  })

  // The problem list cuts its lines at the window's width, and here that cut the reason, which stands last.
  it('lets every line of the editor\'s problem list wrap', async () => {
    await mount()
    const classes = document.querySelector('.launch-blocked')!.className.split(' ')
    expect(classes).toEqual(
      expect.arrayContaining(['[&_[data-problem-list]_:is(p,button)]:whitespace-normal', '[&_[data-problem-list]_:is(p,button)]:wrap-anywhere']),
    )
  })

  // QA: the page runs outside the app root, so with no colour of its own its text was the UA's black on the dark theme.
  it("draws its text in the theme's text colour, the × included", async () => {
    const { container } = await mount()
    expect((container.firstElementChild as HTMLElement).style.color).toBe('var(--text)')
    // The window button names its own colour by class, so nothing here may be inline.
    expect(screen.getByRole('button', { name: 'Close window' }).className.split(' ')).toContain('text-[color:var(--caption-fg)]')
    expect(screen.getByRole('button', { name: 'Close window' }).style.color).toBe('')
    expect(screen.getByRole('heading', { level: 1 }).style.color, "takes its row's colour, which dims").toBe('')
  })
})

describe("LaunchBlockedPage — the shell's rows while the editor cannot show its own", () => {
  it("shows them while the editor's read is on its way, and drops them once it answered", async () => {
    let presets: (v: unknown) => void = () => {}
    const answered = daemon.busCommand.getMockImplementation()!
    daemon.busCommand.mockImplementation((name, args) =>
      name === 'agent.presets' ? new Promise(resolve => (presets = resolve)) : answered(name, args),
    )
    await mount()
    expect(editor()).not.toBeNull()
    expect(shellReasons()).toEqual(REASON_LINES)
    await act(async () => presets(agentView(AGENT, 'reviewer')))
    await advance()
    expect(shellReasons()).toEqual([])
  })

  it("keeps them beside the editor's read error when its read fails", async () => {
    const answered = daemon.busCommand.getMockImplementation()!
    daemon.busCommand.mockImplementation(async (name, args) => {
      if (name === 'agent.presets') throw new Error('daemon gone')
      return answered(name, args)
    })
    await mount()
    expect(shellReasons()).toEqual(REASON_LINES)
    expect(screen.getByRole('alert').textContent).toContain('daemon gone')
  })
})

// ADR-0583
describe('LaunchBlockedPage — a working folder that is not there', () => {
  it("names it once, in the shell's row and then in the editor's problem list, beside the folder field", async () => {
    const reason = {
      kind: 'broken', item: 'working-folder:D:/gone', via: [], code: 'working-folder-not-found', args: { cwd: 'D:/gone', why: 'missing' },
    }
    const line = 'working folder D:\\gone: folder not found'
    let presets: (v: unknown) => void = () => {}
    const answered = daemon.busCommand.getMockImplementation()!
    daemon.answers.set('agent.launchBlocks', { agent_id: AGENT, name: 'reviewer', reasons: [reason] })
    daemon.busCommand.mockImplementation((name, args) =>
      name === 'agent.presets' ? new Promise(resolve => (presets = resolve)) : answered(name, args),
    )
    const shellAnswer = shell.invoke.getMockImplementation()!
    shell.invoke.mockImplementation(async (cmd, args) =>
      cmd === 'launch_blocked_view' ? { ...view, reasons: [reason] } : shellAnswer(cmd, args),
    )
    await mount()
    expect(shellReasons()).toEqual([line])
    await act(async () => presets({ ...agentView(AGENT, 'reviewer'), cwd: 'D:/gone' }))
    await advance()
    expect(shellReasons()).toEqual([])
    const listed = [...document.querySelectorAll('[data-problem-list] li')].map(li => li.textContent)
    expect(listed).toEqual([`⛔ ${line}`])
  })
})

describe("LaunchBlockedPage — the shell's rows after a reuse", () => {
  const NEWER = { ...view, revision: 2, reasons: [{ kind: 'broken', item: 'team/y.yaml', via: [], code: 'not-found', args: {} }] }

  it("show the newer request's rows while the editor reads again, though it holds answers of the earlier one", async () => {
    await mount()
    await advance()
    expect(shellReasons()).toEqual([])
    let presets: (v: unknown) => void = () => {}
    const answered = daemon.busCommand.getMockImplementation()!
    daemon.busCommand.mockImplementation((name, args) =>
      name === 'agent.presets' ? new Promise(resolve => (presets = resolve)) : answered(name, args),
    )
    act(() => emitTo(LABEL, NEWER))
    await advance()
    expect(shellReasons()).toEqual(['team/y.yaml: not found'])
    await act(async () => presets(agentView(AGENT, 'reviewer')))
    await advance()
    expect(shellReasons()).toEqual([])
  })

  it("stay beside the read error when the editor's read again fails", async () => {
    await mount()
    const answered = daemon.busCommand.getMockImplementation()!
    daemon.busCommand.mockImplementation(async (name, args) => {
      if (name === 'agent.launchBlocks') throw new Error('daemon gone')
      return answered(name, args)
    })
    act(() => emitTo(LABEL, NEWER))
    await advance()
    expect(shellReasons()).toEqual(['team/y.yaml: not found'])
    expect(screen.getByRole('alert').textContent).toContain('daemon gone')
  })

  it('drop once the re-reads answered, though they answered before the newer view was drawn', async () => {
    await mount()
    await advance()
    expect(shellReasons()).toEqual([])
    await act(async () => {
      emitTo(LABEL, NEWER)
      // The re-reads land while the push's render is still pending.
      await vi.advanceTimersByTimeAsync(0)
    })
    await advance()
    expect(calls('agent.presets')).toHaveLength(2)
    expect(shellReasons()).toEqual([])
  })

  it("take at most the problem list's share of the window and scroll past it", async () => {
    daemon.attach.mockImplementation(() => new Promise<void>(() => {}))
    await mount()
    const list = document.querySelector<HTMLElement>('[data-launch-blocked-reasons]')!
    expect([list.style.maxHeight, list.style.overflowY]).toEqual([PROBLEM_LIST_MAX_HEIGHT, 'auto'])
  })
})

describe('LaunchBlockedPage — the agent it shows', () => {
  it("replaces the agent with what the shell pushes to this window and reads again; ignores another window's push and an older view", async () => {
    await mount()
    expect(calls('agent.presets')).toHaveLength(1)
    act(() => {
      emitTo('light-0a1b2c3d-2', { ...view, revision: 9, agent_id: OTHER })
      emitTo(LABEL, { ...view, revision: 3 })
      emitTo(LABEL, { ...view, revision: 2, agent_id: OTHER })
    })
    await advance()
    expect(editor()?.getAttribute('data-agent-target')).toBe(AGENT)
    // The reuse (revision 3) re-read the editor's view.
    expect(calls('agent.presets')).toHaveLength(2)
  })

  it('reads after its listener is registered and keeps a push newer than the late read', async () => {
    let answer: (v: unknown) => void = () => {}
    shell.invoke.mockImplementation((cmd: string) =>
      cmd === 'launch_blocked_view'
        ? new Promise(resolve => (answer = resolve))
        : Promise.resolve(cmd === 'light_window_view' ? LIGHT_VIEW : undefined),
    )
    await mount()
    expect(shellCalls('launch_blocked_view')).toHaveLength(1)
    expect(shell.listeners.some(l => l.event === 'launch-blocked:updated' && l.target === LABEL)).toBe(true)
    act(() => emitTo(LABEL, { ...view, revision: 5, agent_id: OTHER }))
    await act(async () => answer({ ...view, revision: 4 }))
    await advance()
    expect(editor()?.getAttribute('data-agent-target')).toBe(OTHER)
  })
})

describe('LaunchBlockedPage — the title', () => {
  it("follows the agent's new name with the editor's next read, without a new view of the shell", async () => {
    await mount()
    const title = () => screen.getByRole('heading', { level: 1 }).textContent
    expect(title()).toBe('Presets - reviewer')
    daemon.answers.set(`agent.presets ${AGENT}`, agentView(AGENT, 'renamed'))
    await act(() => invalidateLibrary())
    await advance()
    expect(title()).toBe('Presets - renamed')
  })

  // T-374 (3)
  it("is the presets window's from the first paint, in both languages, and the same when the last reason is gone", async () => {
    const reason = { kind: 'broken', item: 'working-folder:D:/gone', via: [], code: 'working-folder-not-found', args: { cwd: 'D:/gone', why: 'missing' } }
    daemon.answers.set('agent.launchBlocks', { agent_id: AGENT, name: 'reviewer', reasons: [reason] })
    const title = () => screen.getByRole('heading', { level: 1 }).textContent
    const listed = () => document.querySelectorAll('[data-problem-list] li').length
    const atFirstPaint: unknown[] = []
    firstPaint.mockImplementation(() => atFirstPaint.push(title()))
    await mount()
    await advance()
    expect(atFirstPaint[0]).toBe('Presets - reviewer')
    expect(listed()).toBe(1)
    expect(title()).toBe('Presets - reviewer')

    daemon.answers.set('agent.launchBlocks', { agent_id: AGENT, name: 'reviewer', reasons: [] })
    await act(() => invalidateLibrary())
    await advance()
    expect(listed()).toBe(0)
    expect(title()).toBe('Presets - reviewer')
    try {
      act(() => setLanguage('ko'))
      expect(title()).toBe('프리셋 - reviewer') // hangul-ok
    } finally {
      act(() => setLanguage('en'))
    }
  })
})

describe("LaunchBlockedPage — the editor's no-card mode", () => {
  async function expandAttached() {
    await mount()
    fireEvent.click(row('review.yaml'))
    await advance()
  }

  it('a row press only selects — no card opens', async () => {
    await expandAttached()
    fireEvent.click(row('rules.md'))
    await advance()
    expect(row('rules.md').hasAttribute('data-selected')).toBe(true)
    expect(document.querySelector('[data-detail-card]')).toBeNull()
  })

  it('a press on empty space in the window clears the selected row', async () => {
    await expandAttached()
    expect(row('review.yaml').hasAttribute('data-selected')).toBe(true)
    fireEvent.mouseDown(document.querySelector('.launch-blocked')!)
    expect(row('review.yaml').hasAttribute('data-selected')).toBe(false)
  })

  it('its fixes are × and [Relink] only — no "+", no "⇐", no ⋮⋮', async () => {
    const missing = { kind: 'missing', item: 'team/gone.yaml', via: [], code: 'not-found', args: {} } as const
    daemon.answers.set(`agent.presets ${AGENT}`, {
      ...agentView(AGENT, 'reviewer'),
      presets: [ATTACHED, 'team/gone.yaml'],
      problems: [missing],
    })
    await mount()
    expect(within(row('review.yaml')).getByRole('button', { name: 'Remove review.yaml' })).toBeTruthy()
    expect(within(row('gone.yaml')).getByRole('button', { name: 'Relink gone.yaml' })).toBeTruthy()
    expect(screen.queryByRole('button', { name: 'Add to Presets' })).toBeNull()
    expect(screen.queryByRole('button', { name: /library slot first|Add selected preset/ })).toBeNull()
    expect(document.querySelector('[data-reorder-index]')).toBeNull()
  })

  it("a double-click goes to the item through the shell's find-and-focus — no library number", async () => {
    await expandAttached()
    fireEvent.doubleClick(row('rules.md'))
    await advance()
    expect(shellCalls('library_screen_command').map(([, a]) => a)).toEqual([
      { name: 'libraryView.reveal', args: { path: 'team/rules.md' } },
    ])
  })
})

describe('LaunchBlockedPage — closing', () => {
  const closes = () => shellCalls('close_light_window').length

  it("the editor's root takes the focus when it first shows — no re-read for it — and Esc there closes the window", async () => {
    await mount()
    expect(document.activeElement).toBe(editor())
    expect(calls('agent.presets')).toHaveLength(1)
    fireEvent.keyDown(editor()!, { key: 'Escape' })
    expect(closes()).toBe(1)
  })

  // T-241 (8): before the editor shows (link not yet tried, or the view unread) nothing in the page held the focus — it sat on <body>.
  it("the page's root holds the focus until the editor shows, then the editor's root takes it — no re-read for either", async () => {
    let attached: () => void = () => {}
    daemon.attach.mockImplementation(() => new Promise<void>(resolve => (attached = resolve)))
    await mount()
    expect(editor()).toBeNull()
    expect(document.activeElement).toBe(document.querySelector('.launch-blocked'))
    await act(async () => attached())
    await advance()
    expect(document.activeElement).toBe(editor())
    expect(calls('agent.presets')).toHaveLength(1)
  })

  it("the page's root holds the focus when the view cannot be read", async () => {
    shell.invoke.mockImplementation(async (cmd: string) => {
      if (cmd === 'light_window_view') return LIGHT_VIEW
      if (cmd === 'launch_blocked_view') throw new Error('not a block window')
      return undefined
    })
    vi.spyOn(console, 'warn').mockImplementation(() => {})
    await mount()
    expect(screen.getByRole('alert')).toBeTruthy()
    expect(document.activeElement).toBe(document.querySelector('.launch-blocked'))
  })

  it('closes through the shell with × and with Esc; another key does not', async () => {
    await mount()
    fireEvent.click(screen.getByRole('button', { name: 'Close window' }))
    fireEvent.keyDown(window, { key: 'Escape' })
    fireEvent.keyDown(window, { key: 'Enter' })
    expect(closes()).toBe(2)
  })

  it('an Esc that closes the row menu leaves the window open', async () => {
    await mount()
    fireEvent.click(row('review.yaml'))
    await advance()
    fireEvent.contextMenu(row('rules.md'))
    const menu = screen.getByRole('menu')
    fireEvent.keyDown(menu, { key: 'Escape' })
    expect(screen.queryByRole('menu')).toBeNull()
    expect(closes()).toBe(0)
  })

  it.each(['in the search field', 'on the body, after a press on the heading'])('an Esc that closes the relink popover leaves the window open: the focus %s', async where => {
    const missing = { kind: 'missing', item: 'team/gone.yaml', via: [], code: 'not-found', args: {} } as const
    daemon.answers.set(`agent.presets ${AGENT}`, { ...agentView(AGENT, 'reviewer'), presets: ['team/gone.yaml'], problems: [missing] })
    await mount()
    fireEvent.click(within(row('gone.yaml')).getByRole('button', { name: 'Relink gone.yaml' }))
    await advance()
    const field = within(screen.getByRole('dialog')).getByRole('searchbox')
    expect(document.activeElement).toBe(field)
    if (where !== 'in the search field') act(() => field.blur())
    fireEvent.keyDown(document.activeElement!, { key: 'Escape' })
    expect(screen.queryByRole('dialog')).toBeNull()
    expect(closes()).toBe(0)
  })

  // ADR-0591 decision 7: these run the real edits of the editor in the window.
  describe('waits for what was sent', () => {
    const ask = (n: number) => act(() => emitTo(LABEL, { ask: n }, 'light-window:close'))
    const settled = () => shellCalls('settle_light_window_close').map(([, args]) => args)

    /** Holds the daemon's answer to `name`. */
    function holdBack(name: string) {
      const answer = daemon.busCommand.getMockImplementation()!
      let reply: { resolve: (v: unknown) => void; reject: (e: unknown) => void } | null = null
      daemon.busCommand.mockImplementation((n, args) =>
        n === name ? new Promise((resolve, reject) => (reply = { resolve, reject })) : answer(n, args),
      )
      return {
        resolve: async (v: unknown) => {
          await act(async () => reply!.resolve(v))
          await advance()
        },
        reject: async (e: unknown) => {
          await act(async () => reply!.reject(e))
          await advance()
        },
      }
    }

    it('closes at once with nothing on its way; another window is not asked', async () => {
      await mount()
      act(() => emitTo('light-0a1b2c3d-2', { ask: 1 }, 'light-window:close'))
      await advance()
      expect(settled()).toEqual([])
      ask(2)
      await advance()
      expect(settled()).toEqual([{ ask: 2, close: true }])
    })

    it('a preset on its way out: the window closes after the answer', async () => {
      await mount()
      const detach = holdBack('agent.detachPreset')
      fireEvent.click(within(row('review.yaml')).getByRole('button', { name: 'Remove review.yaml' }))
      await advance()
      expect(calls('agent.detachPreset')).toHaveLength(1)
      ask(1)
      await advance()
      expect(settled()).toEqual([])
      await detach.resolve({ ...agentView(AGENT, 'reviewer'), presets: [] })
      expect(settled()).toEqual([{ ask: 1, close: true }])
    })

    it('an edit that fails keeps the window open with its line; the next close asks again', async () => {
      await mount()
      const detach = holdBack('agent.detachPreset')
      fireEvent.click(within(row('review.yaml')).getByRole('button', { name: 'Remove review.yaml' }))
      await advance()
      ask(1)
      await detach.reject(new Error('disk full'))
      expect(settled()).toEqual([{ ask: 1, close: false }])
      expect(document.body.textContent).toContain('disk full')
      ask(2)
      await advance()
      expect(settled()).toEqual([
        { ask: 1, close: false },
        { ask: 2, close: true },
      ])
    })

    it.each([
      ['goes through', true],
      ['fails', false],
    ])('a working-folder change that %s', async (_how, done) => {
      await mount()
      const change = holdBack('agent.setWorkspace')
      const field = screen.getByDisplayValue(/D:.work/)
      fireEvent.change(field, { target: { value: 'D:/other' } })
      fireEvent.keyDown(field, { key: 'Enter' })
      await advance()
      expect(calls('agent.setWorkspace')).toHaveLength(1)
      ask(1)
      await advance()
      expect(settled()).toEqual([])
      if (done) await change.resolve({})
      else await change.reject(new Error('no such folder'))
      expect(settled()).toEqual([{ ask: 1, close: done }])
    })

    function sendFolder() {
      const field = screen.getByDisplayValue(/D:.work/)
      fireEvent.change(field, { target: { value: 'D:/other' } })
      fireEvent.keyDown(field, { key: 'Enter' })
    }
    const sendDetach = () => fireEvent.click(within(row('review.yaml')).getByRole('button', { name: 'Remove review.yaml' }))

    // The failed edit is over before the older one, so nothing of it is on its way when the wait ends.
    it('an edit sent during the wait that fails before the older one is done keeps the window open: a folder change during a preset edit', async () => {
      await mount()
      const detach = holdBack('agent.detachPreset')
      const change = holdBack('agent.setWorkspace')
      sendDetach()
      await advance()
      ask(1)
      await advance()
      sendFolder()
      await advance()
      await change.reject(new Error('no such folder'))
      expect(settled()).toEqual([])
      await detach.resolve({ ...agentView(AGENT, 'reviewer'), presets: [] })
      expect(settled()).toEqual([{ ask: 1, close: false }])
      expect(document.body.textContent).toContain('no such folder')
    })

    it('the same, a preset edit during a folder change', async () => {
      await mount()
      const detach = holdBack('agent.detachPreset')
      const change = holdBack('agent.setWorkspace')
      sendFolder()
      await advance()
      ask(1)
      await advance()
      sendDetach()
      await advance()
      await detach.reject(new Error('disk full'))
      expect(settled()).toEqual([])
      await change.resolve({})
      expect(settled()).toEqual([{ ask: 1, close: false }])
      expect(document.body.textContent).toContain('disk full')
    })

    describe('a relink', () => {
      const clean = { fixed: [{ from: 'team/gone.yaml', to: 'team/new.yaml' }], more: 0, written: [], skipped: [], stopped: null }

      it.each<[string, { answer?: object; refused?: string; drafts?: string }, boolean, string]>([
        ['clean', {}, true, 'Relinked'],
        ['with a file it could not rewrite', { answer: { skipped: [{ path: 'other', code: 'library-unavailable', args: {} }] } }, false, '1 file could not be rewritten'],
        [
          'stopped before the end',
          { answer: { stopped: { path: 'team/q.yaml', code: 'write-failed', args: {}, message: 'disk full' } } },
          false,
          'Stopped before the end',
        ],
        ['whose drafts did not follow', { drafts: 'map refused' }, false, 'Unsaved drafts still name the old paths: map refused'],
        ['refused', { refused: 'link down' }, false, 'Not relinked: link down'],
      ])('%s: closes only with nothing to read', async (_case, { answer, refused, drafts }, closed, line) => {
        const missing = { kind: 'missing', item: 'team/gone.yaml', via: [], code: 'not-found', args: {} } as const
        daemon.answers.set(`agent.presets ${AGENT}`, { ...agentView(AGENT, 'reviewer'), presets: ['team/gone.yaml'], problems: [missing] })
        daemon.answers.set('library.refresh', { errors: [] })
        daemon.answers.set('library.list', {
          rows: [{ path: 'team/new.yaml', kind: 'Preset', name: 'new.yaml', references: 0, description: '' }],
          folders: [],
          unavailable: [],
        })
        const shellAnswer = shell.invoke.getMockImplementation()!
        shell.invoke.mockImplementation(async (cmd, args) => {
          if (cmd !== 'draft_apply_map') return shellAnswer(cmd, args)
          if (drafts !== undefined) throw new Error(drafts)
          return { map: {} }
        })
        vi.spyOn(console, 'error').mockImplementation(() => {})
        // The result list draws only the rows that fit.
        vi.spyOn(HTMLElement.prototype, 'clientHeight', 'get').mockReturnValue(600)
        await mount()
        const relink = holdBack('library.relink')
        fireEvent.click(within(row('gone.yaml')).getByRole('button', { name: 'Relink gone.yaml' }))
        const popover = screen.getByRole('dialog')
        await advance(SEARCH_DELAY_MS)
        await advance()
        fireEvent.click(within(popover).getAllByRole('option')[0])
        await advance()
        ask(1)
        await advance()
        expect(settled()).toEqual([])
        if (refused !== undefined) await relink.reject(new Error(refused))
        else await relink.resolve({ ...clean, ...answer })
        expect(screen.getByRole('status').textContent).toContain(line)
        expect(settled()).toEqual([{ ask: 1, close: closed }])
      })
    })

    it('a folder typed and not sent holds nothing, and Esc in the field gives the typing up first', async () => {
      await mount()
      const field = screen.getByDisplayValue(/D:.work/)
      field.focus()
      fireEvent.change(field, { target: { value: 'D:/oth' } })
      fireEvent.keyDown(field, { key: 'Escape' })
      expect(closes()).toBe(0)
      fireEvent.change(field, { target: { value: 'D:/oth' } })
      ask(1)
      await advance()
      expect(settled()).toEqual([{ ask: 1, close: true }])
    })

    it('a close asked before the page listened stands in its view', async () => {
      const answer = shell.invoke.getMockImplementation()!
      shell.invoke.mockImplementation(async (cmd, args) =>
        cmd === 'light_window_view' ? { ...LIGHT_VIEW, closing: { ask: 7 } } : answer(cmd, args),
      )
      await mount()
      expect(settled()).toEqual([{ ask: 7, close: true }])
    })
  })

  it('a press outside the editor, or the window losing its focus, leaves it open', async () => {
    await mount()
    fireEvent.mouseDown(document.body)
    fireEvent.blur(window)
    expect(closes()).toBe(0)
    expect(editor()).not.toBeNull()
  })
})
