// ADR-0491: the launch entry points — what an activation reply carries reaches them, and the caller's promise keeps its outcome.

import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'

const busCommand = vi.hoisted(() => vi.fn(async (_name: string, _args: unknown): Promise<unknown> => ({ recorded: true })))
vi.mock('../api/clientFactory', () => ({ agentClient: { busCommand } }))

import { BusCommandError, LaunchRefusedError, OutcomeUnknownError, type SpawnAnswer } from '../api/agentClient'
import type { ProblemRow } from '../api/busTypes'
import type { AgentInfo, AgentProfile } from '../api/types'
import { useLaunchNoticeQueue } from './launchNoticeQueue'
import {
  announceCreate,
  handOverLaunch,
  handOverLaunchAnswer,
  loggable,
  newCreate,
  onRefusedCreate,
  receiveLaunchRefusal,
  reportRefusedCreate,
  startingCreates,
  subscribeStartingCreates,
} from './launchFeedback'
import { useAgentStore } from '../store/agentStore'

beforeEach(() => {
  busCommand.mockClear()
  useLaunchNoticeQueue.setState({ pending: [], entries: [], hosts: 1 })
})

afterEach(() => {
  vi.restoreAllMocks()
  useLaunchNoticeQueue.setState({ pending: [], entries: [], hosts: 0 })
})

const AGENT = { id: 'a1' } as AgentInfo
const ROW = { code: 'folder-listing-partial', args: { folder: 'D:/big' }, line: null, text: 'Notice: …' }

function answer(notices: SpawnAnswer['notices'], noticeToken: string | null = null): SpawnAnswer {
  return { agent: AGENT, notices, noticeToken, noticesChanged: noticeToken !== null }
}

describe('handOverLaunch', () => {
  it('resolves the agent after handing its notices to the notice entry point', async () => {
    const info = vi.spyOn(console, 'info').mockImplementation(() => {})
    await expect(handOverLaunch('a1', Promise.resolve(answer([ROW])))).resolves.toBe(AGENT)
    expect(info).toHaveBeenCalledWith('[launchNotices] agent=a1 count=1 codes=folder-listing-partial')
  })

  it('hands nothing over for a start without notices or a token', async () => {
    const info = vi.spyOn(console, 'info').mockImplementation(() => {})
    await handOverLaunch(null, Promise.resolve(answer([])))
    expect(info).not.toHaveBeenCalled()
    expect(useLaunchNoticeQueue.getState().entries).toEqual([])
    expect(busCommand).not.toHaveBeenCalled()
  })

  it('hands a structured refusal to the block entry point and rejects with it unchanged', async () => {
    const info = vi.spyOn(console, 'info').mockImplementation(() => {})
    const reason = { kind: 'broken', item: 'team/p.yaml', via: [], code: 'preset-cycle', args: {} }
    const refusal = new LaunchRefusedError('launch refused', { reasons: [reason] }, 'a9')
    await expect(handOverLaunch(null, Promise.reject(refusal))).rejects.toBe(refusal)
    expect(info).toHaveBeenCalledWith('[launchBlocked] agent=new created=a9 reasons=1 codes=preset-cycle')
    expect(busCommand).not.toHaveBeenCalled()
  })

  it('passes any other rejection on without handing it over', async () => {
    const info = vi.spyOn(console, 'info').mockImplementation(() => {})
    const plain = new Error('NOT_FOUND: no such agent')
    await expect(handOverLaunch('a1', Promise.reject(plain))).rejects.toBe(plain)
    expect(info).not.toHaveBeenCalled()
  })

  it('a hand-over that fails is logged by name, and the outcome stays the reply', async () => {
    vi.spyOn(console, 'info').mockImplementation(() => {})
    const warn = vi.spyOn(console, 'warn').mockImplementation(() => {})
    const row = { kind: 'broken', code: 42, args: {} } as unknown as ProblemRow
    const refusal = new LaunchRefusedError('launch refused', { reasons: [row] }, null)
    await expect(handOverLaunch('a1', Promise.reject(refusal))).rejects.toBe(refusal)
    expect(() => receiveLaunchRefusal('a1', refusal)).not.toThrow()
    expect(warn).toHaveBeenCalledWith('[launchBlocked] hand-over failed: TypeError')
  })
})

// ADR-0491 decision 1: the reply's notices and token reach this window's popup queue; the popup acknowledges once on screen.
describe('handOverLaunchAnswer — the notices and the token reach the popup queue', () => {
  it('resolves the whole answer; the notices and their token are queued for the popup', async () => {
    vi.spyOn(console, 'info').mockImplementation(() => {})
    const whole = answer([ROW], 'tok-1')
    await expect(handOverLaunchAnswer('a1', Promise.resolve(whole))).resolves.toBe(whole)
    expect(useLaunchNoticeQueue.getState().entries.map((e) => [e.agentId, e.notices, e.token])).toEqual([['a1', [ROW], 'tok-1']])
  })

  // ADR-0503 d2: the daemon records a changed empty set itself and sends no token; one that still came with a token is not
  //   acknowledged by the screen.
  it('an empty set shows no popup and acknowledges nothing, even with a token', async () => {
    const info = vi.spyOn(console, 'info').mockImplementation(() => {})
    await handOverLaunchAnswer('a1', Promise.resolve(answer([], 'tok-empty')))
    expect(useLaunchNoticeQueue.getState().entries).toEqual([])
    expect(busCommand).not.toHaveBeenCalled()
    expect(info).not.toHaveBeenCalled()
  })

  // ADR-0503 d2: a changed empty set comes without a token, yet the set still waiting for that agent (a hidden window) is out of
  //   date; an unchanged empty answer (the agent was already running, or shown this set) leaves it.
  it('a changed empty set drops a set still waiting for that agent; an unchanged one keeps it', async () => {
    const waiting = { agentId: 'a1', notices: [ROW], token: 'old', revision: 1 }
    useLaunchNoticeQueue.setState({ pending: [waiting], entries: [], hosts: 0 })
    await handOverLaunchAnswer('a1', Promise.resolve({ agent: AGENT, notices: [], noticeToken: null, noticesChanged: false }))
    expect(useLaunchNoticeQueue.getState().pending).toEqual([waiting])
    await handOverLaunchAnswer('a1', Promise.resolve({ agent: AGENT, notices: [], noticeToken: null, noticesChanged: true }))
    expect(useLaunchNoticeQueue.getState().pending).toEqual([])
    expect(busCommand).not.toHaveBeenCalled()
  })

  it('rows without a token are queued with none', async () => {
    vi.spyOn(console, 'info').mockImplementation(() => {})
    await handOverLaunchAnswer('a1', Promise.resolve(answer([ROW], null)))
    expect(useLaunchNoticeQueue.getState().entries.map((e) => e.token)).toEqual([null])
    expect(busCommand).not.toHaveBeenCalled()
  })

  it('an answer whose token is undefined hands nothing over for no rows', async () => {
    const info = vi.spyOn(console, 'info').mockImplementation(() => {})
    const loose = { agent: AGENT, notices: [] } as unknown as SpawnAnswer
    await handOverLaunchAnswer('a1', Promise.resolve(loose))
    expect(busCommand).not.toHaveBeenCalled()
    expect(info).not.toHaveBeenCalled()
  })
})

// The args of a notice or a block reason are outside text — a pass-through override can hold an inline credential.
describe('what the launch entry points log', () => {
  it('codes and counts only — no args, no rendered line', async () => {
    const info = vi.spyOn(console, 'info').mockImplementation(() => {})
    const notice = { code: 'folder-listing-partial', args: { folder: 'D:/SECRET' }, line: null, text: 'Notice: D:/SECRET' }
    await handOverLaunch('a1', Promise.resolve(answer([notice])))
    const reason = { kind: 'broken', item: 'team/p.yaml', via: [], code: 'codex-passthrough-hooks', args: { arg: 'hooks.Stop=SECRET' } }
    const refusal = new LaunchRefusedError('launch refused', { reasons: [reason] }, null)
    await handOverLaunch('a1', Promise.reject(refusal)).catch(() => undefined)
    expect(info).toHaveBeenCalledTimes(2)
    expect(JSON.stringify(info.mock.calls)).not.toContain('SECRET')
  })

  it('escapes control characters in a code', async () => {
    const info = vi.spyOn(console, 'info').mockImplementation(() => {})
    const notice = { code: 'a\nb', args: {}, line: null, text: 't' }
    await handOverLaunch('a1', Promise.resolve(answer([notice])))
    expect(info).toHaveBeenCalledWith('[launchNotices] agent=a1 count=1 codes=a\\x0ab')
  })

  it('a launch refusal is logged by name, count, first codes and created agent — not its message or its rows', () => {
    const row = (code: unknown) => ({ kind: 'broken', item: 'team/p.yaml', via: [], code, args: { arg: 'SECRET' } }) as ProblemRow
    const message = 'launch blocked: error team/SECRET.yaml (codex-passthrough-hooks)'
    const refusal = new LaunchRefusedError(message, { reasons: ['a', 'b', 'c', 'd'].map(row) }, 'a9')
    expect(loggable(refusal)).toBe('LaunchRefusedError reasons=4 codes=a,b,c created=a9')
    expect(loggable(new LaunchRefusedError(message, null, null))).toBe('LaunchRefusedError reasons=0 codes= created=none')
    expect(loggable(new LaunchRefusedError(message, { reasons: [row(42)] }, null))).toBe(
      'LaunchRefusedError reasons=1 codes=? created=none',
    )
    const plain = new Error('x')
    expect(loggable(plain)).toBe(plain)
  })
})

// ADR-0550 decision 1
describe('reportRefusedCreate', () => {
  it('reaches every listener; one that throws does not keep it from the next, and a withdrawn one hears nothing', () => {
    vi.spyOn(console, 'warn').mockImplementation(() => {})
    const refusal = new LaunchRefusedError('refused', null, 'a9')
    const heard = vi.fn(() => true)
    const offBroken = onRefusedCreate(() => {
      throw new Error('broken')
    })
    const off = onRefusedCreate(heard)
    expect(reportRefusedCreate('a9', refusal)).toBe(true)
    expect(heard).toHaveBeenCalledExactlyOnceWith('a9', refusal)
    off()
    offBroken()
    // No tree shows the row: the caller has to show it elsewhere.
    expect(reportRefusedCreate('a9', refusal)).toBe(false)
    expect(heard).toHaveBeenCalledTimes(1)
  })
})

// ADR-0550 decision 1
describe('announceCreate', () => {
  const inFolder = (id: string, cwd: string) => ({ id, cwd })
  const lists = (agents: ReturnType<typeof inFolder>[], profiles: ReturnType<typeof inFolder>[] = agents) => {
    useAgentStore.getState().setAgents(agents as AgentInfo[])
    useAgentStore.getState().setProfiles(profiles as AgentProfile[])
  }
  /** A create in `cwd` whose answer the test gives. */
  function create(cwd: string) {
    let started!: (id: string) => void
    let failed!: (e: unknown) => void
    const answered = announceCreate(
      newCreate(cwd),
      new Promise<{ agent: { id: string } }>((resolve, reject) => {
        started = id => resolve({ agent: { id } })
        failed = reject
      }),
    )
    const settled = answered.then(
      () => undefined,
      () => undefined,
    )
    return { answered, started: async (id: string) => (started(id), await settled), failed: async (e: unknown) => (failed(e), await settled) }
  }
  const starting = () => [...startingCreates()]

  beforeEach(() => {
    useAgentStore.getState().daemonReplaced()
    lists([inFolder('old', 'C:/work')])
  })

  it('the agent that appears in that folder is starting until the answer, by the list that has it first and in either spelling', async () => {
    const heard = vi.fn()
    const off = subscribeStartingCreates(heard)
    const made = create('C:\\work')
    expect(starting()).toEqual([])
    lists([inFolder('old', 'C:/work'), inFolder('else', 'C:/other')])
    expect(starting()).toEqual([])
    expect(heard).not.toHaveBeenCalled()
    // The daemon lists the running agent before the saved one.
    useAgentStore.getState().setAgents([inFolder('old', 'C:/work'), inFolder('new', 'C:\\work')] as AgentInfo[])
    expect(starting()).toEqual(['new'])
    lists([inFolder('old', 'C:/work'), inFolder('new', 'C:/work')])
    expect(starting()).toEqual(['new'])
    expect(heard).toHaveBeenCalledTimes(1)
    await made.started('new')
    expect(starting()).toEqual([])
    expect(heard).toHaveBeenCalledTimes(2)
    off()
  })

  it.each([
    ['a refusal that names the agent', new LaunchRefusedError('refused', null, 'new')],
    ['a lost answer', new OutcomeUnknownError('connection lost')],
    ['a failure that names none', new Error('no such folder')],
  ])('%s ends it too, and reaches the caller unchanged', async (_what, error) => {
    const made = create('C:/work')
    const caught = made.answered.catch((e: unknown) => e)
    lists([inFolder('old', 'C:/work'), inFolder('new', 'C:/work')])
    expect(starting()).toEqual(['new'])
    await made.failed(error)
    expect(starting()).toEqual([])
    await expect(caught).resolves.toBe(error)
  })

  it('two creates in one folder at once: each row that appears is starting, and each answer ends the row it names', async () => {
    const first = create('C:/work')
    const second = create('C:/work')
    lists([inFolder('old', 'C:/work'), inFolder('b', 'C:/work')])
    expect(starting()).toEqual(['b'])
    // The first row to come was the second create's.
    await second.started('b')
    expect(starting()).toEqual([])
    lists([inFolder('old', 'C:/work'), inFolder('b', 'C:/work'), inFolder('a', 'C:/work')])
    expect(starting()).toEqual(['a'])
    await first.started('a')
    expect(starting()).toEqual([])
  })

  it('two rows up when the answers cross: the one still without an answer stays starting', async () => {
    const first = create('C:/work')
    const second = create('C:/work')
    lists([inFolder('old', 'C:/work'), inFolder('b', 'C:/work'), inFolder('a', 'C:/work')])
    expect(starting().sort()).toEqual(['a', 'b'])
    await second.started('b')
    expect(starting()).toEqual(['a'])
    await first.failed(new LaunchRefusedError('refused', null, 'a'))
    expect(starting()).toEqual([])
  })

  it.each([
    ['a refusal of its launch', new LaunchRefusedError('refused', null, null)],
    ['a refusal in words alone', new Error('no such folder')],
    ["the bus's refusal", new BusCommandError({ code: 'CONFLICT', message: 'refused' })],
  ])('a create that failed without having made an agent (%s) gives back the one it was taken for', async (_what, error) => {
    const first = create('C:/work')
    const second = create('C:/work')
    lists([inFolder('old', 'C:/work'), inFolder('b', 'C:/work')])
    await first.failed(error)
    // The second create's all along.
    expect(starting()).toEqual(['b'])
    await second.started('b')
    expect(starting()).toEqual([])
  })

  it.each([
    ['the connection went', new OutcomeUnknownError('connection lost')],
    ["the daemon's deadline", new BusCommandError({ code: 'TIMEOUT', message: 'no answer' })],
  ])('a create whose answer was lost (%s) keeps it', async (_what, error) => {
    const first = create('C:/work')
    const second = create('C:/work')
    lists([inFolder('old', 'C:/work'), inFolder('b', 'C:/work')])
    await first.failed(error)
    expect(starting()).toEqual([])
    lists([inFolder('old', 'C:/work'), inFolder('b', 'C:/work'), inFolder('a', 'C:/work')])
    expect(starting()).toEqual(['a'])
    await second.started('a')
  })

  it('no row is taken while the lists have not come, nor from the lists of another daemon', async () => {
    useAgentStore.getState().daemonReplaced()
    const early = create('C:/work')
    lists([inFolder('old', 'C:/work')])
    expect(starting()).toEqual([])
    await early.started('new')

    const made = create('C:/work')
    lists([inFolder('old', 'C:/work'), inFolder('new', 'C:/work')])
    useAgentStore.getState().daemonReplaced()
    expect(starting()).toEqual([])
    lists([inFolder('other', 'C:/work')])
    expect(starting()).toEqual([])
    await made.failed(new Error('gone'))
  })
})
