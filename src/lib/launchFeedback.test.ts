// ADR-0491: the launch entry points — what an activation reply carries reaches them, and the caller's promise keeps its outcome.

import { afterEach, describe, expect, it, vi } from 'vitest'

import { LaunchRefusedError, type SpawnAnswer } from '../api/agentClient'
import type { ProblemRow } from '../api/busTypes'
import type { AgentInfo } from '../api/types'
import { handOverLaunch, loggable, receiveLaunchRefusal } from './launchFeedback'

afterEach(() => {
  vi.restoreAllMocks()
})

const AGENT = { id: 'a1' } as AgentInfo
const ROW = { code: 'folder-listing-partial', args: { folder: 'D:/big' }, line: null, text: 'Notice: …' }

describe('handOverLaunch', () => {
  it('resolves the agent after handing its notices to the notice entry point', async () => {
    const info = vi.spyOn(console, 'info').mockImplementation(() => {})
    const answer: SpawnAnswer = { agent: AGENT, notices: [ROW] }
    await expect(handOverLaunch('a1', Promise.resolve(answer))).resolves.toBe(AGENT)
    expect(info).toHaveBeenCalledWith('[launchNotices] agent=a1 count=1 codes=folder-listing-partial')
  })

  it('hands nothing over for a start without notices', async () => {
    const info = vi.spyOn(console, 'info').mockImplementation(() => {})
    await handOverLaunch(null, Promise.resolve({ agent: AGENT, notices: [] }))
    expect(info).not.toHaveBeenCalled()
  })

  it('hands a structured refusal to the block entry point and rejects with it unchanged', async () => {
    const info = vi.spyOn(console, 'info').mockImplementation(() => {})
    const reason = { kind: 'broken', item: 'team/p.yaml', via: [], code: 'preset-cycle', args: {} }
    const refusal = new LaunchRefusedError('launch refused', { reasons: [reason] }, 'a9')
    await expect(handOverLaunch(null, Promise.reject(refusal))).rejects.toBe(refusal)
    expect(info).toHaveBeenCalledWith('[launchBlocked] agent=new created=a9 reasons=1 codes=preset-cycle')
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

// The args of a notice or a block reason are outside text — a pass-through override can hold an inline credential.
describe('what the launch entry points log', () => {
  it('codes and counts only — no args, no rendered line', async () => {
    const info = vi.spyOn(console, 'info').mockImplementation(() => {})
    const notice = { code: 'folder-listing-partial', args: { folder: 'D:/SECRET' }, line: null, text: 'Notice: D:/SECRET' }
    await handOverLaunch('a1', Promise.resolve({ agent: AGENT, notices: [notice] }))
    const reason = { kind: 'broken', item: 'team/p.yaml', via: [], code: 'codex-passthrough-hooks', args: { arg: 'hooks.Stop=SECRET' } }
    const refusal = new LaunchRefusedError('launch refused', { reasons: [reason] }, null)
    await handOverLaunch('a1', Promise.reject(refusal)).catch(() => undefined)
    expect(info).toHaveBeenCalledTimes(2)
    expect(JSON.stringify(info.mock.calls)).not.toContain('SECRET')
  })

  it('escapes control characters in a code', async () => {
    const info = vi.spyOn(console, 'info').mockImplementation(() => {})
    const notice = { code: 'a\nb', args: {}, line: null, text: 't' }
    await handOverLaunch('a1', Promise.resolve({ agent: AGENT, notices: [notice] }))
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
