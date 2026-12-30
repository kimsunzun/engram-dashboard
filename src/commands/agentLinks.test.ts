import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'

const shell = vi.hoisted(() => ({
  place: vi.fn(async (_agentId: string): Promise<string> => 'none'),
  focusLast: vi.fn(async (_agentId: string): Promise<boolean> => false),
  invoke: vi.fn(async (_cmd: string, _args?: unknown): Promise<unknown> => undefined),
  listeners: [] as { event: string; target: string | undefined; handler: (e: { payload: unknown }) => void }[],
}))
vi.mock('../api/agentPlace', () => ({ showAgentPlace: (agentId: string) => shell.place(agentId) }))
vi.mock('../api/libraryScreenCommand', () => ({ focusLast: (agentId: string) => shell.focusLast(agentId) }))
vi.mock('@tauri-apps/api/core', () => ({ invoke: (cmd: string, args?: unknown) => shell.invoke(cmd, args) }))
vi.mock('@tauri-apps/api/event', () => ({
  listen: async (event: string, handler: (e: { payload: unknown }) => void, options?: { target?: string }) => {
    const entry = { event, target: options?.target, handler }
    shell.listeners.push(entry)
    return () => shell.listeners.splice(shell.listeners.indexOf(entry), 1)
  },
}))
vi.mock('@tauri-apps/api/window', () => ({ getCurrentWindow: () => ({ label: 'slot-popup-1' }) }))

import { AGENT_ROW_COMMAND, installAgentRowAnswers, showAgentLink } from './agentLinks'
import { __resetRegistryForTest, register } from './registry'

beforeEach(() => {
  __resetRegistryForTest()
  shell.place.mockReset()
  shell.place.mockResolvedValue('none')
  shell.focusLast.mockReset()
  shell.focusLast.mockResolvedValue(false)
  shell.invoke.mockClear()
  shell.listeners.length = 0
})

afterEach(() => {
  __resetRegistryForTest()
})

const tree = (answer: unknown) => {
  const select = vi.fn(async () => answer)
  register({ id: AGENT_ROW_COMMAND, title: () => 'select', run: select })
  return select
}

describe('showAgentLink — the agent-link rule (SD17 · CP5)', () => {
  it.each(['window', 'slot', 'row', 'none'])('what the shell brought forward (%s) is the answer, and this window looks nowhere itself', async place => {
    const select = tree({ selected: true })
    shell.place.mockResolvedValue(place)
    await expect(showAgentLink('id-7')).resolves.toBe(place)
    expect(shell.place).toHaveBeenCalledWith('id-7')
    expect(select).not.toHaveBeenCalled()
    expect(shell.focusLast).not.toHaveBeenCalled()
  })

  it('a refusal of the shell rejects with it', async () => {
    shell.place.mockRejectedValue(new Error('gone'))
    await expect(showAgentLink('id-7')).rejects.toThrow('gone')
  })
})

describe('showAgentLink on a phone: its open preset slot, then the row, all from the page', () => {
  beforeEach(() => {
    document.documentElement.dataset.device = 'phone'
  })
  afterEach(() => {
    delete document.documentElement.dataset.device
    expect(shell.place).not.toHaveBeenCalled()
  })

  it('an open slot wins, and the tree is not touched', async () => {
    const select = tree({ selected: true })
    shell.focusLast.mockResolvedValueOnce(true)
    await expect(showAgentLink('id-7')).resolves.toBe('slot')
    expect(select).not.toHaveBeenCalled()
  })

  it('none open: agentTree.select {agent: id} on the human path; selected = the row was shown', async () => {
    const select = tree({ selected: true })
    await expect(showAgentLink('id-7')).resolves.toBe('row')
    expect(select).toHaveBeenCalledWith({ agent: 'id-7' }, { human: true })
  })

  it('selected: false (no tree here, or no such row) — or any other answer — counts as not shown', async () => {
    tree({ selected: false })
    await expect(showAgentLink('id-7')).resolves.toBe('none')
    __resetRegistryForTest()
    tree(undefined)
    await expect(showAgentLink('id-7')).resolves.toBe('none')
  })

  it('no row command registered yet: nothing changes and the caller is told', async () => {
    await expect(showAgentLink('id-7')).resolves.toBe('none')
  })

  it('a refusal of the tree rejects with it', async () => {
    register({ id: AGENT_ROW_COMMAND, title: () => 'select', run: async () => Promise.reject(new Error('tree refused')) })
    await expect(showAgentLink('id-7')).rejects.toThrow('tree refused')
  })
})

describe('installAgentRowAnswers — the shell asks this window for the row (ADR-0591)', () => {
  const answers = () => shell.invoke.mock.calls.filter(([cmd]) => cmd === 'agent_row_shown').map(([, args]) => args)
  const ask = (ask: number) => shell.listeners[0].handler({ payload: { agent: 'id-7', ask } })

  it("answers whether it selected the row, as a person's press, and hears only what is sent to this window", async () => {
    vi.spyOn(console, 'warn').mockImplementation(() => {})
    const stop = installAgentRowAnswers()
    await vi.waitFor(() => expect(shell.listeners).toHaveLength(1))
    expect(shell.listeners[0]).toMatchObject({ event: 'agent-tree:show-row', target: 'slot-popup-1' })
    ask(1)
    await vi.waitFor(() => expect(answers()).toHaveLength(1))
    const select = tree({ selected: true })
    ask(2)
    await vi.waitFor(() => expect(answers()).toHaveLength(2))
    expect(select).toHaveBeenCalledWith({ agent: 'id-7' }, { human: true })
    select.mockRejectedValue(new Error('tree refused'))
    ask(3)
    await vi.waitFor(() => expect(answers()).toHaveLength(3))
    expect(answers()).toEqual([
      { ask: 1, shown: false },
      { ask: 2, shown: true },
      { ask: 3, shown: false },
    ])
    stop()
    expect(shell.listeners).toEqual([])
    vi.restoreAllMocks()
  })
})
