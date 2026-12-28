
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'

const clientMock = vi.hoisted(() => ({
  spawnAgent: vi.fn(async (): Promise<unknown> => ({ agent: { id: 'new-agent' }, notices: [], noticeToken: null, noticesChanged: false })),
  renameProfile: vi.fn(async () => undefined),
  createHarnessProfile: vi.fn(async () => ({ id: 'new-profile' })),
  // listProfiles as called by refreshProfiles(eventBus) — for checking the store/tree update right after creation. Default []
  //   (each test loads the created profile with mockResolvedValueOnce).
  listProfiles: vi.fn(async () => [] as unknown[]),
  cancelQueuedInput: vi.fn(async (): Promise<string> => 'requested'),
  interruptAgent: vi.fn(async (): Promise<void> => undefined),
}))
vi.mock('../api/clientFactory', () => ({
  agentClient: {
    spawnAgent: (...args: unknown[]) => clientMock.spawnAgent(...(args as [])),
    renameProfile: (...args: unknown[]) => clientMock.renameProfile(...(args as [])),
    createHarnessProfile: (...args: unknown[]) => clientMock.createHarnessProfile(...(args as [])),
    listProfiles: (...args: unknown[]) => clientMock.listProfiles(...(args as [])),
    cancelQueuedInput: (...args: unknown[]) => clientMock.cancelQueuedInput(...(args as [])),
    interruptAgent: (...args: unknown[]) => clientMock.interruptAgent(...(args as [])),
  },
  getAgentClient: vi.fn(),
}))

// agentlist.createAgent picks the cwd with the shell's folder picker (pickFolder → os_pick_folder) — pick/cancel is controlled per test.
const pickMock = vi.hoisted(() => ({ pickFolder: vi.fn(async (_title: string) => null as string | null) }))
vi.mock('../api/localOs', () => ({
  pickFolder: (title: string) => pickMock.pickFolder(title),
}))

const noticeQueueMock = vi.hoisted(() => vi.fn())
vi.mock('../lib/launchNoticeQueue', async importOriginal => ({
  ...(await importOriginal<typeof import('../lib/launchNoticeQueue')>()),
  queueLaunchNotices: noticeQueueMock,
}))

import './agentCommands' // side-effect register
import { getCommand, list, run, runAsHuman } from './registry'
import { INPUT_LOCKED_REFUSAL, LaunchRefusedError, OutcomeUnknownError } from '../api/agentClient'
import { clearCreateFailures, createFailures } from '../lib/createFailures'
import { onRefusedCreate, startingCreates } from '../lib/launchFeedback'
import { fireAndForget, runFromKey } from './dispatch'
import { __resetKeyFailuresForTest, keyFailures } from '../keymap/keyFailures'
import type { KeyContext } from './registry'
import { buildSlotMenu } from './slotMenu'
import { useAgentStore } from '../store/agentStore'
import { pendingInterrupt, useInterruptStore } from '../store/interruptStore'

beforeEach(() => {
  clientMock.spawnAgent.mockClear()
  clientMock.renameProfile.mockClear()
  clientMock.createHarnessProfile.mockClear()
  clientMock.listProfiles.mockClear()
  clientMock.cancelQueuedInput.mockReset()
  clientMock.cancelQueuedInput.mockImplementation(async () => 'requested')
  clientMock.interruptAgent.mockReset()
  clientMock.interruptAgent.mockImplementation(async () => undefined)
  pickMock.pickFolder.mockReset()
  useAgentStore.setState({ profiles: [] })
  useInterruptStore.setState({ pending: {}, views: {} })
  clearCreateFailures()
})
afterEach(() => {
  useAgentStore.setState({ profiles: [] })
})

describe('agent.spawn routing', () => {
  it('raw cwd + harness → spawnAgent(trimmed cwd, trimmed harness), no mode = the harness default', () => {
    run('agent.spawn', { cwd: '  C:/new/path  ', harness: ' codex ' })
    expect(clientMock.spawnAgent).toHaveBeenCalledWith('C:/new/path', 'codex', undefined)
  })

  it('mode is accepted in any letter case and passed on in its declared spelling', () => {
    run('agent.spawn', { cwd: 'C:/x', harness: 'claude', mode: 'terminal' })
    expect(clientMock.spawnAgent).toHaveBeenCalledWith('C:/x', 'claude', 'Terminal')
  })

  it("harness.list's mode words are taken: chat is StreamJson, in any letter case", () => {
    run('agent.spawn', { cwd: 'C:/x', harness: 'claude', mode: 'chat' })
    run('agent.spawn', { cwd: 'C:/x', harness: 'claude', mode: 'Chat' })
    expect(clientMock.spawnAgent.mock.calls).toEqual([
      ['C:/x', 'claude', 'StreamJson'],
      ['C:/x', 'claude', 'StreamJson'],
    ])
  })

  // ADR-0448: no creation door picks the harness — no default here, as on the bus `agent.spawn --cwd`.
  it('no harness, a blank one or a non-string → throw, nothing sent', () => {
    expect(() => run('agent.spawn', { cwd: 'C:/x' })).toThrow(/harness is required/)
    expect(() => run('agent.spawn', { cwd: 'C:/x', harness: '  ' })).toThrow(/harness is required/)
    expect(() => run('agent.spawn', { cwd: 'C:/x', harness: 7 })).toThrow(/harness is required/)
    expect(clientMock.spawnAgent).not.toHaveBeenCalled()
  })

  it('an invalid mode → throw, nothing sent', () => {
    expect(() => run('agent.spawn', { cwd: 'C:/x', harness: 'claude', mode: 'json' })).toThrow(/agent\.spawn: invalid mode: json/)
    expect(clientMock.spawnAgent).not.toHaveBeenCalled()
  })

  it('parent set → throw (nesting not supported)', () => {
    expect(() => run('agent.spawn', { cwd: 'C:/x', harness: 'claude', parent: 'p1' })).toThrow(/parent nesting not supported/)
    expect(clientMock.spawnAgent).not.toHaveBeenCalled()
  })

  it('empty/blank cwd → throw', () => {
    expect(() => run('agent.spawn', { cwd: '   ', harness: 'claude' })).toThrow(/cwd is empty/)
    expect(() => run('agent.spawn', { harness: 'claude' })).toThrow(/cwd is empty/)
    expect(clientMock.spawnAgent).not.toHaveBeenCalled()
  })

  // ADR-0491 · failure-reporting rule e: the LLM caller reads the notice rows a person sees in the popup.
  it('answers {agent, notices}', async () => {
    vi.spyOn(console, 'info').mockImplementation(() => {})
    const row = { code: 'folder-listing-partial', args: { folder: 'D:/big' }, line: null, text: 'Notice: …' }
    clientMock.spawnAgent.mockResolvedValueOnce({ agent: { id: 'a1' }, notices: [row], noticeToken: null, noticesChanged: false })
    await expect(run('agent.spawn', { cwd: 'C:/w', harness: 'claude' })).resolves.toEqual({ agent: { id: 'a1' }, notices: [row] })
  })

  it('a launch block rejects with the LaunchRefusedError carrying the bus refusal code and args', async () => {
    vi.spyOn(console, 'info').mockImplementation(() => {})
    const reason = { kind: 'broken', item: 'team/p.yaml', via: [], code: 'preset-cycle', args: {} }
    clientMock.spawnAgent.mockRejectedValueOnce(new LaunchRefusedError('launch refused', { reasons: [reason] }, null))
    const err = await (run('agent.spawn', { cwd: 'C:/w', harness: 'claude' }) as Promise<unknown>).then(
      () => null,
      (e: unknown) => e,
    )
    expect(err).toBeInstanceOf(LaunchRefusedError)
    expect((err as LaunchRefusedError).code).toBe('CONFLICT')
    expect((err as LaunchRefusedError).args).toEqual({ reasons: [reason] })
  })
})

// ── agent.rename(§5 — ADR-0061) ──────────────────────────────────────────────
describe('agent.rename routing', () => {
  it('id + name → renameProfile(id, trimmed)', () => {
    run('agent.rename', { id: '  a1  ', name: '  my agent  ' })
    expect(clientMock.renameProfile).toHaveBeenCalledWith('a1', 'my agent')
  })
  it('name omitted/empty string → null (clear the override)', () => {
    run('agent.rename', { id: 'a1' })
    expect(clientMock.renameProfile).toHaveBeenCalledWith('a1', null)
    clientMock.renameProfile.mockClear()
    run('agent.rename', { id: 'a1', name: '   ' })
    expect(clientMock.renameProfile).toHaveBeenCalledWith('a1', null)
  })
  it('empty id → throw (no silent no-op)', () => {
    expect(() => run('agent.rename', { name: 'x' })).toThrow(/id is empty/)
    expect(clientMock.renameProfile).not.toHaveBeenCalled()
  })
})

// ADR-0550 decision 1: agentlist.create* makes the agent and starts it.
describe('agent_list creation-family routing', () => {
  // Minimal shape of the created profile (AgentProfile) — the value loaded into the store/tree via refreshProfiles → setProfiles.
  const createdProfile = { id: 'p-created', cwd: 'C:/work/engram', display_name: null }

  it('createTerminal → creates and starts a claude agent with outputFormat=Terminal', async () => {
    pickMock.pickFolder.mockResolvedValueOnce('C:/work/engram')
    clientMock.listProfiles.mockResolvedValueOnce([createdProfile])

    await run('agentlist.createTerminal', {})

    // ADR-0492: the folder comes from the shell's picker, titled in the screen's language.
    expect(pickMock.pickFolder).toHaveBeenCalledWith('Select agent working directory')

    expect(clientMock.spawnAgent).toHaveBeenCalledWith('C:/work/engram', 'claude', 'Terminal')
    expect(clientMock.listProfiles).toHaveBeenCalledTimes(1)
    expect(useAgentStore.getState().profiles).toEqual([createdProfile])
    expect(clientMock.createHarnessProfile).not.toHaveBeenCalled()
  })

  it('createJson → creates and starts a claude agent with outputFormat=StreamJson', async () => {
    pickMock.pickFolder.mockResolvedValueOnce('C:/work/engram')
    clientMock.listProfiles.mockResolvedValueOnce([createdProfile])

    await run('agentlist.createJson', {})

    expect(clientMock.spawnAgent).toHaveBeenCalledWith('C:/work/engram', 'claude', 'StreamJson')
    expect(clientMock.listProfiles).toHaveBeenCalledTimes(1)
    expect(useAgentStore.getState().profiles).toEqual([createdProfile])
    expect(clientMock.createHarnessProfile).not.toHaveBeenCalled()
  })

  // ★The door where a human picks the codex interactive TUI★ — like its siblings it makes the agent and starts it. ★`runAsHuman` here measures the human path, not a gate★ — `humanOnly` was lifted and the two entry points are the same; the LLM side is measured by the entry below.
  it('createCodex (human path) → creates and starts a codex agent with outputFormat=Terminal', async () => {
    pickMock.pickFolder.mockResolvedValueOnce('C:/work/engram')
    clientMock.listProfiles.mockResolvedValueOnce([createdProfile])

    await runAsHuman('agentlist.createCodex', {})

    expect(clientMock.spawnAgent).toHaveBeenCalledWith('C:/work/engram', 'codex', 'Terminal')
    expect(clientMock.listProfiles).toHaveBeenCalledTimes(1)
    expect(useAgentStore.getState().profiles).toEqual([createdProfile])
    expect(clientMock.createHarnessProfile).not.toHaveBeenCalled()
  })

  // ★The place that measures that the mode axis really splits★ — the two codex doors make the same codex agent, so
  //   if the mode is not carried or both carry the same value, one of the entry above and this entry goes red.
  it('createCodexJson (human path) → creates and starts a codex agent with outputFormat=StreamJson', async () => {
    pickMock.pickFolder.mockResolvedValueOnce('C:/work/engram')
    clientMock.listProfiles.mockResolvedValueOnce([createdProfile])

    await runAsHuman('agentlist.createCodexJson', {})

    expect(clientMock.spawnAgent).toHaveBeenCalledWith('C:/work/engram', 'codex', 'StreamJson')
    expect(clientMock.listProfiles).toHaveBeenCalledTimes(1)
    expect(useAgentStore.getState().profiles).toEqual([createdProfile])
    expect(clientMock.createHarnessProfile).not.toHaveBeenCalled()
  })

  // Same gate as sibling `createCodex` (open) — only one side opening or closing is the regression this entry blocks.
  it('createCodexJson: the LLM entry point (registry.run) also makes and starts the same agent as the human path', async () => {
    pickMock.pickFolder.mockResolvedValueOnce('C:/work/engram')
    clientMock.listProfiles.mockResolvedValueOnce([createdProfile])

    await run('agentlist.createCodexJson', {})

    expect(clientMock.spawnAgent).toHaveBeenCalledWith('C:/work/engram', 'codex', 'StreamJson')
  })

  // ★The third creation door — both entry points open the same door★ (the old `humanOnly` gate was lifted).
  // This entry is **a human menu and an LLM command at once**. What kept that double role closed was the **caller axis**, whose premise (the LLM cannot get past codex's trust confirmation modal) died by measurement, and ADR-0448 removed the per-harness LLM creation policy — no creation door closes on its caller.
  // ★So what these two measure was flipped★: reviving a caller gate here turns them red.
  it('createCodex: the LLM entry point (registry.run) also makes and starts the same agent as the human path', async () => {
    pickMock.pickFolder.mockResolvedValueOnce('C:/work/engram')
    clientMock.listProfiles.mockResolvedValueOnce([createdProfile])

    await run('agentlist.createCodex', {})

    expect(clientMock.spawnAgent).toHaveBeenCalledWith('C:/work/engram', 'codex', 'Terminal')
  })

  it('createCodex: the human path (tree menu → fireAndForget) still makes codex', async () => {
    pickMock.pickFolder.mockResolvedValueOnce('C:/work/engram')
    clientMock.listProfiles.mockResolvedValueOnce([createdProfile])

    // This is the very call `SlotContextMenu` uses for menu items (`fireAndForget(id, …)` in that file).
    fireAndForget('agentlist.createCodex')

    await vi.waitFor(() => expect(clientMock.spawnAgent).toHaveBeenCalled())
    expect(clientMock.spawnAgent).toHaveBeenCalledWith('C:/work/engram', 'codex', 'Terminal')
  })

  it('createAgent (parametric): StreamJson by default without arguments, the given value when args.outputFormat is set', async () => {
    pickMock.pickFolder.mockResolvedValueOnce('C:/work/engram')
    clientMock.listProfiles.mockResolvedValueOnce([createdProfile])
    await run('agentlist.createAgent', {})
    expect(clientMock.spawnAgent).toHaveBeenLastCalledWith('C:/work/engram', 'claude', 'StreamJson')
    expect(clientMock.listProfiles).toHaveBeenCalledTimes(1)
    expect(useAgentStore.getState().profiles).toEqual([createdProfile])
    pickMock.pickFolder.mockResolvedValueOnce('C:/work/engram')
    await run('agentlist.createAgent', { outputFormat: 'Terminal' })
    expect(clientMock.spawnAgent).toHaveBeenLastCalledWith('C:/work/engram', 'claude', 'Terminal')
  })

  // ★Case-insensitive acceptance + normalization to the declared spelling★: the value sent to the backend must be 'Terminal'·'StreamJson', not the caller's spelling — so the wire is byte-identical to before.
  it('createAgent (parametric): outputFormat accepted case-insensitively → normalized to the declared spelling and passed on', async () => {
    for (const [given, expected] of [
      ['terminal', 'Terminal'],
      ['TERMINAL', 'Terminal'],
      ['streamjson', 'StreamJson'],
      ['StreamJSON', 'StreamJson'],
    ] as const) {
      pickMock.pickFolder.mockResolvedValueOnce('C:/work/engram')
      clientMock.listProfiles.mockResolvedValueOnce([createdProfile])
      await run('agentlist.createAgent', { outputFormat: given })
      expect(clientMock.spawnAgent).toHaveBeenLastCalledWith('C:/work/engram', 'claude', expected)
    }
  })

  // Failure-reporting rule b: the caller of `run` is not a person, so nothing shows on the person's screen.
  it('createAgent (parametric): invalid outputFormat → explicit throw and a log line, no band, no dialog, no agent made', async () => {
    const warn = vi.spyOn(console, 'warn').mockImplementation(() => {})
    await expect(run('agentlist.createAgent', { outputFormat: 'in\nvalid' })).rejects.toThrow(/invalid outputFormat: in\nvalid/)
    expect(createFailures()).toEqual([])
    expect(warn.mock.calls).toEqual([[expect.stringContaining('agentlist.createAgent'), expect.stringContaining('invalid outputFormat: in\\nvalid')]])
    expect(pickMock.pickFolder).not.toHaveBeenCalled()
    expect(clientMock.createHarnessProfile).not.toHaveBeenCalled()
    expect(clientMock.spawnAgent).not.toHaveBeenCalled()
    warn.mockRestore()
  })

  it('answers {agent, notices}, and the start notices reach the launch-notice popup', async () => {
    pickMock.pickFolder.mockResolvedValueOnce('C:/work/engram')
    const row = { code: 'X', args: {} }
    clientMock.spawnAgent.mockResolvedValueOnce({ agent: { id: 'made' }, notices: [row], noticeToken: null, noticesChanged: true })
    await expect(run('agentlist.createJson', {})).resolves.toEqual({ agent: { id: 'made' }, notices: [row] })
    expect(noticeQueueMock).toHaveBeenCalledWith('made', [row], null)
  })

  it('a refused start names the created agent to the agent trees, re-reads the list and rejects', async () => {
    const refused = new LaunchRefusedError('refused', { reasons: [] } as never, 'asleep-1')
    const seen: unknown[] = []
    const off = onRefusedCreate((id, refusal) => {
      seen.push([id, refusal])
      return true
    })
    try {
      pickMock.pickFolder.mockResolvedValueOnce('C:/work/engram')
      clientMock.spawnAgent.mockRejectedValueOnce(refused)
      clientMock.listProfiles.mockResolvedValueOnce([createdProfile])
      await expect(run('agentlist.createJson', {})).rejects.toBe(refused)
      expect(seen).toEqual([['asleep-1', refused]])
      expect(useAgentStore.getState().profiles).toEqual([createdProfile])
      // The row says it, so no band does.
      expect(createFailures()).toEqual([])
    } finally {
      off()
    }
  })

  it.each([
    ['answered', async () => ({ agent: { id: 'made' }, notices: [], noticeToken: null, noticesChanged: false })],
    ['refused', async () => Promise.reject(new LaunchRefusedError('refused', null, 'made'))],
  ])('the agent that appears in the folder counts as starting until the start is %s', async (_how, settle) => {
    // Another daemon: its agents are other ones, whatever their ids here.
    useAgentStore.getState().daemonReplaced()
    useAgentStore.setState({ agents: [], agentsLoaded: true, profiles: [], profilesLoaded: true })
    pickMock.pickFolder.mockResolvedValueOnce('C:\\work\\engram')
    let answer!: () => void
    clientMock.spawnAgent.mockImplementationOnce(() => new Promise(resolve => (answer = () => resolve(settle()))))
    const ended = Promise.resolve(run('agentlist.createJson', {})).catch(() => undefined)
    await vi.waitFor(() => expect(clientMock.spawnAgent).toHaveBeenCalled())
    useAgentStore.setState({ agents: [{ id: 'made', cwd: 'C:/work/engram' } as never] })
    expect([...startingCreates()]).toEqual(['made'])
    answer()
    await ended
    expect([...startingCreates()]).toEqual([])
    useAgentStore.setState({ agents: [] })
  })

  // Failure-reporting rule a: no row carries these, so each goes on a band — whichever create command it was.
  const block = { reasons: [{ kind: 'broken', item: 'team/p.yaml', via: [], code: 'preset-cycle', args: {} }] }
  it.each<[string, () => void, unknown]>([
    ['a launch block found before the agent was saved', () => {}, new LaunchRefusedError('blocked', block, null)],
    ['a chat program that is not installed', () => {}, new Error('spawn failed: chat launch refused: not found')],
    ['a saved agent whose row no tree shows', () => {}, new LaunchRefusedError('refused', null, 'asleep-1')],
    ['the folder dialog failing', () => pickMock.pickFolder.mockReset().mockRejectedValueOnce(new Error('no dialog')), null],
  ])('%s → rejects and goes on a band', async (_what, arrange, error) => {
    for (const id of ['createAgent', 'createJson', 'createTerminal', 'createCodex', 'createCodexJson']) {
      clearCreateFailures()
      pickMock.pickFolder.mockResolvedValueOnce('C:/work/engram')
      if (error !== null) clientMock.spawnAgent.mockRejectedValueOnce(error)
      arrange()
      const thrown = await Promise.resolve(run(`agentlist.${id}`, {})).then(() => null, (e: unknown) => e)
      expect(thrown, id).toBeInstanceOf(Error)
      expect(createFailures().map(failure => failure.error), id).toEqual([thrown])
    }
  })

  it('the next try takes the last band off, a cancelled dialog does not', async () => {
    pickMock.pickFolder.mockResolvedValueOnce('C:/work/engram')
    clientMock.spawnAgent.mockRejectedValueOnce(new Error('down'))
    await expect(run('agentlist.createJson', {})).rejects.toThrow('down')
    pickMock.pickFolder.mockResolvedValueOnce(null)
    await run('agentlist.createJson', {})
    expect(createFailures()).toHaveLength(1)
    pickMock.pickFolder.mockResolvedValueOnce('C:/work/engram')
    await run('agentlist.createJson', {})
    expect(createFailures()).toEqual([])
  })

  it.each([
    ['a lost answer', new OutcomeUnknownError('connection lost')],
    ['a refusal', new LaunchRefusedError('refused', null, 'asleep-1')],
  ])('%s that ends after the phone was given another PC is told nowhere', async (_what, error) => {
    const told = vi.fn(() => true)
    const off = onRefusedCreate(told)
    try {
      pickMock.pickFolder.mockResolvedValueOnce('C:/work/engram')
      clientMock.spawnAgent.mockRejectedValueOnce(error)
      // The list is read again whichever way the start went; that read ends on the next PC.
      clientMock.listProfiles.mockImplementationOnce(async () => {
        useAgentStore.getState().daemonReplaced()
        return []
      })
      await expect(run('agentlist.createJson', {})).rejects.toBe(error)
      expect(createFailures()).toEqual([])
      expect(told).not.toHaveBeenCalled()
    } finally {
      off()
    }
  })

  it('a lost answer keeps its band until a new agent appears in that folder; one that is there already gets none', async () => {
    const at = (id: string, cwd: string) => ({ ...createdProfile, id, cwd }) as never
    const old = at('old', 'C:/work/engram')
    const lose = async (after: unknown[]) => {
      useAgentStore.setState({ agentsLoaded: true, profiles: [old], profilesLoaded: true })
      pickMock.pickFolder.mockResolvedValueOnce('C:\\work\\engram')
      clientMock.spawnAgent.mockRejectedValueOnce(new OutcomeUnknownError('no reply'))
      clientMock.listProfiles.mockResolvedValueOnce(after)
      await expect(run('agentlist.createJson', {})).rejects.toThrow('no reply')
    }
    await lose([old])
    expect(createFailures()).toHaveLength(1)
    useAgentStore.setState({ profiles: [old, at('other', 'C:/work/else')] })
    expect(createFailures()).toHaveLength(1)
    useAgentStore.setState({ profiles: [old, at('new', 'C:/work/engram')] })
    expect(createFailures()).toEqual([])

    await lose([old, at('new-2', 'C:/work/engram')])
    expect(createFailures()).toEqual([])

    // Running there before the create, though its profile has not come yet: not the one the create made.
    useAgentStore.setState({ agents: [at('running', 'C:/work/engram')] })
    await lose([old])
    useAgentStore.setState({ profiles: [old, at('running', 'C:/work/engram')] })
    expect(createFailures()).toHaveLength(1)
    // The running list can have the new one first.
    useAgentStore.setState({ agents: [at('running', 'C:/work/engram'), at('new-3', 'C:/work/engram')] })
    expect(createFailures()).toEqual([])
    useAgentStore.setState({ agents: [] })

    // Without the running list an agent of before could not be told from a new one, so nothing takes the band off.
    useAgentStore.setState({ agentsLoaded: false, profiles: [old], profilesLoaded: true })
    pickMock.pickFolder.mockResolvedValueOnce('C:/work/engram')
    clientMock.spawnAgent.mockRejectedValueOnce(new OutcomeUnknownError('no reply'))
    clientMock.listProfiles.mockResolvedValueOnce([old])
    await expect(run('agentlist.createJson', {})).rejects.toThrow('no reply')
    useAgentStore.setState({ agents: [at('early', 'C:/work/engram')], agentsLoaded: true, profiles: [old, at('early', 'C:/work/engram')] })
    expect(createFailures()).toHaveLength(1)
    useAgentStore.setState({ agents: [] })

    // A refusal is news whatever appears.
    pickMock.pickFolder.mockResolvedValueOnce('C:/work/engram')
    clientMock.spawnAgent.mockRejectedValueOnce(new Error('refused'))
    await expect(run('agentlist.createJson', {})).rejects.toThrow('refused')
    useAgentStore.setState({ profiles: [old, at('newer', 'C:/work/engram')] })
    expect(createFailures()).toHaveLength(1)
  })

  it("a lost answer keeps its band while the new agent in that folder is another create's", async () => {
    const at = (id: string) => ({ ...createdProfile, id, cwd: 'C:/work/engram' }) as never
    useAgentStore.setState({ agents: [], agentsLoaded: true, profiles: [], profilesLoaded: true })
    const settle: { ok: (answer: unknown) => void; no: (e: unknown) => void }[] = []
    const ended: Promise<unknown>[] = []
    // Both on their way before the first is lost.
    for (let i = 0; i < 2; i++) {
      pickMock.pickFolder.mockResolvedValueOnce('C:/work/engram')
      clientMock.spawnAgent.mockImplementationOnce(() => new Promise((ok, no) => settle.push({ ok, no })))
      ended.push(Promise.resolve(run('agentlist.createJson', {})).catch(() => undefined))
      await vi.waitFor(() => expect(settle).toHaveLength(i + 1))
    }
    clientMock.listProfiles.mockResolvedValueOnce([])
    settle[0].no(new OutcomeUnknownError('no reply'))
    await ended[0]
    expect(createFailures()).toHaveLength(1)
    // Listed before its create is answered, as the daemon does it.
    useAgentStore.setState({ agents: [at('second')] })
    expect(createFailures()).toHaveLength(1)
    expect([...startingCreates()]).toEqual(['second'])
    clientMock.listProfiles.mockResolvedValueOnce([at('second')])
    settle[1].ok({ agent: { id: 'second' }, notices: [], noticeToken: null, noticesChanged: false })
    await ended[1]
    expect(createFailures()).toHaveLength(1)
    // The lost one made its agent after all.
    useAgentStore.setState({ profiles: [at('second'), at('first')] })
    expect(createFailures()).toEqual([])
    useAgentStore.setState({ agents: [] })
  })

  it.each([
    ['a key', () => runFromKey('agentlist.createJson', {}, { key: 'f9', target: null, repeat: false, args: {} } as unknown as KeyContext)],
    ['the menu', () => fireAndForget('agentlist.createJson', {})],
  ])('run from %s, the failure shows once: its own band, no command-failure band', async (_from, start) => {
    vi.spyOn(console, 'warn').mockImplementation(() => {})
    __resetKeyFailuresForTest()
    pickMock.pickFolder.mockResolvedValueOnce('C:/work/engram')
    clientMock.spawnAgent.mockRejectedValueOnce(new Error('down'))
    start()
    await vi.waitFor(() => expect(console.warn).toHaveBeenCalled())
    expect(createFailures()).toHaveLength(1)
    expect(keyFailures()).toEqual([])
    vi.mocked(console.warn).mockRestore()
  })

  // The command declares that it shows its failures (`showsFailures`), so the band is the only place this one shows.
  it('run from a key with a wrong outputFormat, the refusal shows on a band, before any dialog', async () => {
    vi.spyOn(console, 'warn').mockImplementation(() => {})
    __resetKeyFailuresForTest()
    runFromKey('agentlist.createAgent', { outputFormat: 'Json' }, { key: 'f9', target: null, repeat: false, args: {} } as unknown as KeyContext)
    await vi.waitFor(() => expect(console.warn).toHaveBeenCalled())
    expect(createFailures().map(failure => String(failure.error))).toEqual([expect.stringContaining('invalid outputFormat: Json')])
    expect(keyFailures()).toEqual([])
    expect(pickMock.pickFolder).not.toHaveBeenCalled()
    vi.mocked(console.warn).mockRestore()
  })

  it('cancel (dialog null) → no-op (client and refetch not called)', async () => {
    pickMock.pickFolder.mockResolvedValueOnce(null)
    await run('agentlist.createTerminal', {})
    expect(clientMock.createHarnessProfile).not.toHaveBeenCalled()
    expect(clientMock.spawnAgent).not.toHaveBeenCalled()
    expect(clientMock.listProfiles).not.toHaveBeenCalled()
    expect(useAgentStore.getState().profiles).toEqual([])
  })
})

// ── agent_list pane menu = one-level submenu container (ADR-0078 / ADR-0065) ──────────────
// registerSlotMenu has already contributed the container through the side-effect import.
describe('agent_list creation submenu (ADR-0078)', () => {
  it('"Create agent" container + 4 children (declaration order Json→Terminal→Codex→CodexJson)', () => {
    const items = buildSlotMenu('agent_list')
    const container = items.find(i => i.title === 'Create agent')
    expect(container).toBeDefined()
    expect(container?.children?.length).toBe(4)
    expect(container?.children?.map(c => c.id)).toEqual([
      'agentlist.createJson',
      'agentlist.createTerminal',
      'agentlist.createCodex',
      'agentlist.createCodexJson',
    ])
  })
})

// ── ADR-0231: the queued input ✕ and the LLM shake the same handle ─────────────────────────────────────
describe('agent.cancelQueuedInput', () => {
  it('registered and has no help — not on the bus list (it is a name the daemon answers, so if listed the whole registration bundle is bounced)', () => {
    expect(getCommand('agent.cancelQueuedInput')).toBeDefined()
    expect(getCommand('agent.cancelQueuedInput')?.help).toBeUndefined()
    expect(list().find((c) => c.id === 'agent.cancelQueuedInput')?.help).toBeUndefined()
  })

  it('calls agentClient.cancelQueuedInput with agentId·inputId and returns the outcome word', async () => {
    await expect(run('agent.cancelQueuedInput', { agentId: ' a1 ', inputId: 'q1' })).resolves.toEqual({
      outcome: 'requested',
    })
    expect(clientMock.cancelQueuedInput).toHaveBeenCalledWith('a1', 'q1')
  })

  it('returns an unknown outcome word as is too', async () => {
    clientMock.cancelQueuedInput.mockImplementation(async () => 'deferred')
    await expect(run('agent.cancelQueuedInput', { agentId: 'a1', inputId: 'q1' })).resolves.toEqual({
      outcome: 'deferred',
    })
  })

  it('a lease refusal text that came without a code reads as CONFLICT', async () => {
    clientMock.cancelQueuedInput.mockImplementation(async () => {
      throw new Error(INPUT_LOCKED_REFUSAL)
    })
    await expect(run('agent.cancelQueuedInput', { agentId: 'a1', inputId: 'q1' })).rejects.toThrow(
      `CONFLICT: ${INPUT_LOCKED_REFUSAL}`,
    )
  })

  it('a lease refusal text that came as a bare string like the operating carrier also reads as CONFLICT', async () => {
    clientMock.cancelQueuedInput.mockImplementation(async () => {
      throw INPUT_LOCKED_REFUSAL
    })
    await expect(run('agent.cancelQueuedInput', { agentId: 'a1', inputId: 'q1' })).rejects.toThrow(
      `CONFLICT: ${INPUT_LOCKED_REFUSAL}`,
    )
  })

  it('another refusal (NOT_FOUND) that came as a bare string is rethrown as the string', async () => {
    clientMock.cancelQueuedInput.mockImplementation(async () => {
      throw 'NOT_FOUND: no waiting input'
    })
    await expect(run('agent.cancelQueuedInput', { agentId: 'a1', inputId: 'q1' })).rejects.toBe(
      'NOT_FOUND: no waiting input',
    )
  })

  it('a refusal that is neither a string nor an Error is left alone', async () => {
    const odd = { code: 'X' }
    clientMock.cancelQueuedInput.mockImplementation(async () => {
      throw odd
    })
    await expect(run('agent.cancelQueuedInput', { agentId: 'a1', inputId: 'q1' })).rejects.toBe(odd)
  })

  it('a failure with a code (NOT_FOUND) and another code-less failure (disconnect) are left as they are', async () => {
    clientMock.cancelQueuedInput.mockImplementation(async () => {
      throw new Error('NOT_FOUND: no waiting input')
    })
    await expect(run('agent.cancelQueuedInput', { agentId: 'a1', inputId: 'q1' })).rejects.toThrow(
      /^NOT_FOUND: no waiting input$/,
    )
    clientMock.cancelQueuedInput.mockImplementation(async () => {
      throw new Error('connection lost')
    })
    await expect(run('agent.cancelQueuedInput', { agentId: 'a1', inputId: 'q1' })).rejects.toThrow(
      /^connection lost$/,
    )
  })

  it('throws without sending for an empty agentId·inputId', async () => {
    await expect(run('agent.cancelQueuedInput', { agentId: '  ', inputId: 'q1' })).rejects.toThrow(/agentId/)
    await expect(run('agent.cancelQueuedInput', { agentId: 'a1' })).rejects.toThrow(/inputId/)
    expect(clientMock.cancelQueuedInput).not.toHaveBeenCalled()
  })

  it('the human path (✕ click → fireAndForget) calls the same command too', async () => {
    fireAndForget('agent.cancelQueuedInput', { agentId: 'a1', inputId: 'q2' })
    await Promise.resolve()
    expect(clientMock.cancelQueuedInput).toHaveBeenCalledWith('a1', 'q2')
  })

  // settings-ui rule 6: the band says no answer came, not that the cancel failed.
  it('a ✕ whose answer was lost shows a band without an error', async () => {
    const warn = vi.spyOn(console, 'warn').mockImplementation(() => {})
    __resetKeyFailuresForTest()
    clientMock.cancelQueuedInput.mockRejectedValueOnce(new OutcomeUnknownError('connection lost'))
    fireAndForget('agent.cancelQueuedInput', { agentId: 'a1', inputId: 'q2' })
    await vi.waitFor(() => expect(keyFailures()).toHaveLength(1))
    expect(keyFailures()[0]).toMatchObject({ key: null, commandId: 'agent.cancelQueuedInput', message: null })
    __resetKeyFailuresForTest()
    warn.mockRestore()
  })
})

// ── ADR-0237: the chat area's Esc and the LLM shake the same handle ─────────────────────────────────────
describe('agent.interrupt', () => {
  it('registered and has no help — not on the bus list (it is a name the daemon answers, so if listed the whole registration bundle is bounced)', () => {
    expect(getCommand('agent.interrupt')).toBeDefined()
    expect(getCommand('agent.interrupt')?.help).toBeUndefined()
    expect(list().find((c) => c.id === 'agent.interrupt')?.help).toBeUndefined()
  })

  it('calls agentClient.interruptAgent with agentId and returns requested', async () => {
    await expect(run('agent.interrupt', { agentId: ' a1 ' })).resolves.toEqual({ outcome: 'requested' })
    expect(clientMock.interruptAgent).toHaveBeenCalledTimes(1)
    expect(clientMock.interruptAgent).toHaveBeenCalledWith('a1')
  })

  it('throws without sending for an empty, missing or non-string agentId', async () => {
    await expect(run('agent.interrupt', { agentId: '  ' })).rejects.toThrow(/agentId/)
    await expect(run('agent.interrupt', {})).rejects.toThrow(/agentId/)
    await expect(run('agent.interrupt', { agentId: 7 })).rejects.toThrow(/agentId/)
    expect(clientMock.interruptAgent).not.toHaveBeenCalled()
  })

  it('a lease refusal text that came without a code reads as CONFLICT whether it comes as an Error or a bare string', async () => {
    clientMock.interruptAgent.mockImplementation(async () => {
      throw new Error(INPUT_LOCKED_REFUSAL)
    })
    await expect(run('agent.interrupt', { agentId: 'a1' })).rejects.toThrow(`CONFLICT: ${INPUT_LOCKED_REFUSAL}`)
    clientMock.interruptAgent.mockImplementation(async () => {
      throw INPUT_LOCKED_REFUSAL
    })
    await expect(run('agent.interrupt', { agentId: 'a1' })).rejects.toThrow(`CONFLICT: ${INPUT_LOCKED_REFUSAL}`)
  })

  it('other refusals (no turn to interrupt · disconnect) are rethrown in their shape', async () => {
    clientMock.interruptAgent.mockImplementation(async () => {
      throw 'no turn to interrupt'
    })
    await expect(run('agent.interrupt', { agentId: 'a1' })).rejects.toBe('no turn to interrupt')
    clientMock.interruptAgent.mockImplementation(async () => {
      throw new Error('connection lost')
    })
    await expect(run('agent.interrupt', { agentId: 'a1' })).rejects.toThrow(/^connection lost$/)
  })

  it('a lease refusal the caller threw synchronously also reads as CONFLICT', async () => {
    clientMock.interruptAgent.mockImplementation((() => {
      throw new Error(INPUT_LOCKED_REFUSAL)
    }) as unknown as () => Promise<void>)
    await expect(run('agent.interrupt', { agentId: 'a1' })).rejects.toThrow(`CONFLICT: ${INPUT_LOCKED_REFUSAL}`)
  })

  it('the human click path (fireAndForget) calls the same command too, and a refusal is warned, not propagated', async () => {
    const warn = vi.spyOn(console, 'warn').mockImplementation(() => {})
    clientMock.interruptAgent.mockImplementation(async () => {
      throw 'no turn to interrupt'
    })
    fireAndForget('agent.interrupt', { agentId: 'a1' })
    await Promise.resolve()
    await Promise.resolve()
    await Promise.resolve()
    expect(clientMock.interruptAgent).toHaveBeenCalledWith('a1')
    expect(warn).toHaveBeenCalled()
    warn.mockRestore()
  })
})

// ── ADR-0244: 「interrupting」 from sending the interrupt until turn end · no resending meanwhile ───────────────────────────
describe('agent.interrupt — interrupting (ADR-0244)', () => {
  const interrupting = (agentId: string): boolean =>
    pendingInterrupt(useInterruptStore.getState(), agentId) !== undefined

  /** An interrupt request whose answer the test resolves. */
  function deferred(): { resolve: () => void; reject: (e: unknown) => void } {
    const handle = { resolve: () => {}, reject: (_e: unknown) => {} }
    clientMock.interruptAgent.mockImplementation(
      () =>
        new Promise<void>((resolve, reject) => {
          handle.resolve = resolve
          handle.reject = reject
        }),
    )
    return handle
  }

  it('if the agent has a conversation view, it is set as soon as it sends, and stays until turn end even when the interrupt is accepted', async () => {
    useInterruptStore.getState().watch('a1')
    const answer = deferred()
    const result = run('agent.interrupt', { agentId: ' a1 ' }) as Promise<unknown>
    expect(interrupting('a1')).toBe(true)
    expect(interrupting('other')).toBe(false)
    answer.resolve()
    await expect(result).resolves.toEqual({ outcome: 'requested' })
    expect(interrupting('a1')).toBe(true)
    // Clearing at turn end is the conversation view's job (RichSlot.test.tsx).
    useInterruptStore.getState().end('a1')
    expect(interrupting('a1')).toBe(false)
  })

  it.each<[string, () => unknown]>([
    ['lease refusal (CONFLICT)', () => new Error(INPUT_LOCKED_REFUSAL)],
    ['no turn to interrupt (bare string)', () => 'no turn to interrupt'],
    ['disconnect', () => new Error('connection lost')],
  ])('cleared when refused — %s', async (_label, error) => {
    useInterruptStore.getState().watch('a1')
    clientMock.interruptAgent.mockImplementation(async () => {
      throw error()
    })
    await expect(run('agent.interrupt', { agentId: 'a1' })).rejects.toBeDefined()
    expect(interrupting('a1')).toBe(false)
  })

  it('calling again while interrupting does not send and answers with requested', async () => {
    useInterruptStore.getState().watch('a1')
    await expect(run('agent.interrupt', { agentId: 'a1' })).resolves.toEqual({ outcome: 'requested' })
    await expect(run('agent.interrupt', { agentId: 'a1' })).resolves.toEqual({ outcome: 'requested' })
    expect(clientMock.interruptAgent).toHaveBeenCalledTimes(1)
    expect(interrupting('a1')).toBe(true)

    // After the turn ends, the next call sends again.
    useInterruptStore.getState().end('a1')
    await run('agent.interrupt', { agentId: 'a1' })
    expect(clientMock.interruptAgent).toHaveBeenCalledTimes(2)
  })

  it('if the first request is still waiting for an answer, the repeated call follows its outcome — refusal too', async () => {
    useInterruptStore.getState().watch('a1')
    const answer = deferred()
    const first = run('agent.interrupt', { agentId: 'a1' }) as Promise<unknown>
    const second = run('agent.interrupt', { agentId: 'a1' }) as Promise<unknown>
    expect(clientMock.interruptAgent).toHaveBeenCalledTimes(1)
    answer.reject('no turn to interrupt')
    await expect(first).rejects.toBe('no turn to interrupt')
    await expect(second).rejects.toBe('no turn to interrupt')
    expect(interrupting('a1')).toBe(false)
  })

  it("a late refusal of an old request does not clear a newer request's interrupting state", async () => {
    useInterruptStore.getState().watch('a1')
    const oldAnswer = deferred()
    const old = run('agent.interrupt', { agentId: 'a1' }) as Promise<unknown>
    // The turn ended while the old request was waiting for an answer, and a new interrupt is sent in the next turn.
    useInterruptStore.getState().end('a1')
    const newAnswer = deferred()
    const fresh = run('agent.interrupt', { agentId: 'a1' }) as Promise<unknown>
    expect(clientMock.interruptAgent).toHaveBeenCalledTimes(2)

    oldAnswer.reject('no turn to interrupt')
    await expect(old).rejects.toBe('no turn to interrupt')
    expect(interrupting('a1')).toBe(true)
    newAnswer.resolve()
    await expect(fresh).resolves.toEqual({ outcome: 'requested' })
  })

  it('if this window has no conversation view of that agent, it is not set, and calling again sends again', async () => {
    await run('agent.interrupt', { agentId: 'a1' })
    expect(interrupting('a1')).toBe(false)
    await run('agent.interrupt', { agentId: 'a1' })
    expect(clientMock.interruptAgent).toHaveBeenCalledTimes(2)
  })

  it('cleared only when the last conversation view is released — stays while another view of the same agent remains', async () => {
    const releaseA = useInterruptStore.getState().watch('a1')
    const releaseB = useInterruptStore.getState().watch('a1')
    await run('agent.interrupt', { agentId: 'a1' })
    releaseA()
    releaseA() // counted once even when called twice.
    expect(interrupting('a1')).toBe(true)
    releaseB()
    expect(interrupting('a1')).toBe(false)
    expect(useInterruptStore.getState().views).toEqual({})
  })

  it("does not read a prototype name ('constructor') as interrupting", async () => {
    await run('agent.interrupt', { agentId: 'constructor' })
    expect(clientMock.interruptAgent).toHaveBeenCalledWith('constructor')
  })
})

// ADR-0237 · ADR-0244: the conditions of a key — the keymap asks `when`; the chat's own ones reach it through the chat root's attribute
//   (each of them off is measured on the mounted slot, RichSlot.test.tsx).
describe('agent.interrupt from a key — when', () => {
  const when = (over: Partial<KeyContext> = {}): boolean =>
    getCommand('agent.interrupt')!.when!({
      key: 'escape',
      area: 'chat',
      args: { agentId: 'a1' },
      target: null,
      areaElement: document,
      repeat: false,
      ...over,
    })
  /** A chat root saying whether its turn can be interrupted now, with a body and an input. */
  function chat(interruptible: '0' | '1'): Record<'root' | 'body' | 'input', Element> {
    document.body.innerHTML = `<div data-agent-id="a1" data-rich-interruptible="${interruptible}"><div id="body"></div><textarea id="input"></textarea></div>`
    const root = document.body.firstElementChild!
    return { root, body: root.querySelector('#body')!, input: root.querySelector('#input')! }
  }
  afterEach(() => {
    document.body.innerHTML = ''
  })

  it.each(['root', 'body', 'input'] as const)('holds anywhere in a chat whose turn can be interrupted now (%s), and not when it cannot', (place) => {
    expect(when({ target: chat('1')[place] })).toBe(true)
    expect(when({ target: chat('0')[place] })).toBe(false)
  })

  it('does not hold on a repeat (a held Esc)', () => {
    expect(when({ target: chat('1').input, repeat: true })).toBe(false)
  })

  it('does not hold while an overlay marker is anywhere in the window, and holds again when it is gone', () => {
    const { input } = chat('1')
    const overlay = document.body.appendChild(document.createElement('div'))
    overlay.setAttribute('data-engram-overlay', '1')
    expect(when({ target: input })).toBe(false)
    overlay.remove()
    expect(when({ target: input })).toBe(true)
  })

  it('outside a chat (a user row in another area) it holds — the run answers there', () => {
    chat('0')
    expect(when({ target: document.body, area: 'global' })).toBe(true)
    expect(when({ target: null, area: 'global' })).toBe(true)
  })

  it('in the chat of another agent than the one the row names, that chat does not decide — it holds; naming the chat\'s own agent, it does', () => {
    const { input } = chat('0')
    expect(when({ target: input, args: { agentId: 'other' } })).toBe(true)
    expect(when({ target: input, args: { agentId: 'a1' } })).toBe(false)
    // The other conditions still apply.
    expect(when({ target: input, args: { agentId: 'other' }, repeat: true })).toBe(false)
  })

  it('an explicit call does not read it — the LLM path sends whatever the chat says', async () => {
    chat('0')
    await expect(run('agent.interrupt', { agentId: 'a1' })).resolves.toEqual({ outcome: 'requested' })
    expect(clientMock.interruptAgent).toHaveBeenCalledTimes(1)
  })
})

// ADR-0237 · TRD §4-5: from a key, the turn-not-open refusal keeps only its warn line; any other failure shows the key-run band.
describe('agent.interrupt from a key — quietKeyFailures', () => {
  const key = (args: Record<string, unknown>): KeyContext => ({
    key: 'escape',
    area: 'chat',
    args,
    target: null,
    areaElement: document,
    repeat: false,
  })

  beforeEach(() => {
    __resetKeyFailuresForTest()
    vi.spyOn(console, 'warn').mockImplementation(() => {})
  })
  afterEach(() => {
    vi.restoreAllMocks()
  })

  it.each([
    ['claude, bare string', () => 'unsupported: StdioTransport::interrupt (no turn to interrupt)'],
    ['codex, Error', () => new Error('unsupported: CodexAppServerTransport::interrupt (no turn to interrupt)')],
  ])('the turn-not-open refusal (%s) is a warn line, no band', async (_label, refusal) => {
    clientMock.interruptAgent.mockImplementation(async () => {
      throw refusal()
    })
    runFromKey('agent.interrupt', { agentId: 'a1' }, key({ agentId: 'a1' }))
    await vi.waitFor(() => expect(console.warn).toHaveBeenCalled())
    expect(keyFailures()).toEqual([])
  })

  it.each([
    ['a terminal link that cannot interrupt', 'unsupported: PtyTransport::interrupt (terminal mode does not accept the interrupt command — the terminal takes keys directly)'],
    ['a disconnect', 'connection lost'],
    ['the input lease refusal', INPUT_LOCKED_REFUSAL],
  ])('another refusal (%s) shows the band', async (_label, text) => {
    clientMock.interruptAgent.mockImplementation(async () => {
      throw text
    })
    runFromKey('agent.interrupt', { agentId: 'a1' }, key({ agentId: 'a1' }))
    await vi.waitFor(() => expect(keyFailures()).toHaveLength(1))
  })

  it('a missing agentId (a global row pressed in the agent tree) shows the band', async () => {
    runFromKey('agent.interrupt', {}, key({}))
    await vi.waitFor(() => expect(keyFailures()).toHaveLength(1))
    expect(keyFailures()).toEqual([expect.objectContaining({ commandId: 'agent.interrupt' })])
    expect(keyFailures()[0].message).toContain('agentId')
  })
})
