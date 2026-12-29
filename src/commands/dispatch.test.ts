// ADR-0055 (FIX-3/FIX-4)
// ★run() itself is not touched (no loss at await call sites)★ — registry.test.ts guards that contract.

import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'

// The real client looks for the shell at import and warns on the real clock while it retries: a line too many in the counted ones below.
vi.mock('../api/clientFactory', () => ({ agentClient: {} }))

import { BusCommandError, LaunchRefusedError, OutcomeUnknownError } from '../api/agentClient'
import { __resetKeyFailuresForTest, keyFailures } from '../keymap/keyFailures'
import { fireAndForget, reportClickFailure, runAutomatic, runFromKey } from './dispatch'
import { __resetRegistryForTest, register, type KeyContext } from './registry'

beforeEach(() => {
  __resetRegistryForTest()
  __resetKeyFailuresForTest()
})

afterEach(() => {
  vi.restoreAllMocks()
})

describe('fireAndForget (ADR-0055 fire-and-forget safety net)', () => {
  it('runs a synchronous handler and passes the argument (single bag) with the human mark', () => {
    const spy = vi.fn()
    register({ id: 'x', title: () => 'x', run: spy })
    fireAndForget('x', { a: 1 })
    expect(spy).toHaveBeenCalledWith({ a: 1 }, { human: true })
  })

  it('swallows a synchronous throw (no propagation) + warn', () => {
    const warn = vi.spyOn(console, 'warn').mockImplementation(() => {})
    register({ id: 'boom', title: () => 'boom', run: () => { throw new Error('nope') } })
    expect(() => fireAndForget('boom')).not.toThrow()
    expect(warn).toHaveBeenCalled()
  })

  it('swallows an unknown id (run throws) too (so the listener does not die)', () => {
    const warn = vi.spyOn(console, 'warn').mockImplementation(() => {})
    expect(() => fireAndForget('missing.id')).not.toThrow()
    expect(warn).toHaveBeenCalled()
  })

  it('returns a Promise that rejects: swallowed without an unhandled rejection + warn', async () => {
    const warn = vi.spyOn(console, 'warn').mockImplementation(() => {})
    register({ id: 'async.reject', title: () => 'r', run: () => Promise.reject(new Error('async-nope')) })
    fireAndForget('async.reject')
    // Wait for the microtask flush so the .catch runs.
    await Promise.resolve()
    await Promise.resolve()
    expect(warn).toHaveBeenCalled()
  })

  // ADR-0348: a launch refusal's rows carry args (a pass-through override can hold a credential), and its message names item
  //   paths — logged by name, count, codes and created agent only.
  it('warns a launch refusal by name and codes, not its message or the object that carries its rows', async () => {
    const warn = vi.spyOn(console, 'warn').mockImplementation(() => {})
    const reason = { kind: 'broken', item: 'team/p.yaml', via: [], code: 'codex-passthrough-hooks', args: { arg: 'SECRET' } }
    const refusal = new LaunchRefusedError('launch blocked: error team/p.yaml (codex-passthrough-hooks)', { reasons: [reason] }, null)
    register({ id: 'launch.reject', title: () => 'l', run: () => Promise.reject(refusal) })
    fireAndForget('launch.reject')
    await Promise.resolve()
    await Promise.resolve()
    const logged = 'LaunchRefusedError reasons=1 codes=codex-passthrough-hooks created=none'
    expect(warn).toHaveBeenCalledWith("[commands] 'launch.reject' failed (async):", logged)
    register({ id: 'launch.throw', title: () => 'l', run: () => { throw refusal } })
    fireAndForget('launch.throw')
    expect(warn).toHaveBeenCalledWith("[commands] 'launch.throw' failed:", logged)
    expect(JSON.stringify(warn.mock.calls)).not.toContain('team/p.yaml')
  })

  it('swallows a thenable (non-native Promise) reject too (FIX-3: not narrowed by instanceof)', async () => {
    const warn = vi.spyOn(console, 'warn').mockImplementation(() => {})
    const thenable = { then: (_res: unknown, rej: (e: unknown) => void) => rej(new Error('thenable-nope')) }
    register({ id: 'thenable.reject', title: () => 't', run: () => thenable })
    fireAndForget('thenable.reject')
    await Promise.resolve()
    await Promise.resolve()
    expect(warn).toHaveBeenCalled()
  })
})

describe('fireAndForget (failure band — failure-reporting rule a)', () => {
  beforeEach(() => {
    vi.spyOn(console, 'warn').mockImplementation(() => {})
  })

  it('a synchronous throw and an async reject each show a band with the command id and the error, and no key', async () => {
    register({ id: 'boom', title: () => 'Boom', run: () => { throw new Error('nope') } })
    register({ id: 'later', title: () => 'Later', run: () => Promise.reject('refused') })
    fireAndForget('boom')
    expect(keyFailures()).toEqual([expect.objectContaining({ key: null, commandId: 'boom', message: 'nope' })])
    fireAndForget('later')
    await vi.waitFor(() => expect(keyFailures()).toHaveLength(2))
    expect(keyFailures()[1]).toMatchObject({ key: null, commandId: 'later', message: 'refused' })
  })

  it('one band per command: a repeat replaces its text; the same command run by a key keeps its own band', () => {
    let n = 0
    register({ id: 'boom', title: () => 'Boom', run: () => { throw new Error(`n${++n}`) } })
    fireAndForget('boom')
    fireAndForget('boom')
    expect(keyFailures().map(f => f.message)).toEqual(['n2'])
    runFromKey('boom', {}, { key: 'f2', area: 'global', args: {}, target: null, areaElement: document, repeat: false })
    expect(keyFailures().map(f => f.key)).toEqual([null, 'F2'])
  })

  it('reportClickFailure (work the caller runs itself) warns and shows the same band', () => {
    reportClickFailure('tab.switch', new Error('gone'))
    expect(console.warn).toHaveBeenCalledWith("[commands] 'tab.switch' failed:", expect.any(Error))
    expect(keyFailures()).toEqual([expect.objectContaining({ key: null, commandId: 'tab.switch', message: 'gone' })])
  })

  it("reportClickFailure with the caller's words: the band shows them, the one warn line keeps the error", () => {
    const warn = vi.spyOn(console, 'warn').mockImplementation(() => {})
    const err = new Error('gone')
    reportClickFailure('tab.switch', err, '', 'plain words')
    expect(warn.mock.calls).toEqual([["[commands] 'tab.switch' failed:", err]])
    expect(keyFailures()).toEqual([expect.objectContaining({ commandId: 'tab.switch', message: 'plain words' })])
  })
})

// settings-ui rule 6: an unknown outcome is no answer, not a failure — the command may have been applied.
describe('a lost answer (outcome unknown)', () => {
  const key: KeyContext = { key: 'ctrl+k', area: 'global', args: {}, target: null, areaElement: document, repeat: false }

  it.each<[string, () => unknown]>([
    ['a connection lost after the send', () => new OutcomeUnknownError('connection lost')],
    ["the daemon's TIMEOUT", () => new BusCommandError({ code: 'TIMEOUT', message: 'no outcome yet' })],
    ["the daemon's OUTCOME_UNKNOWN", () => new BusCommandError({ code: 'OUTCOME_UNKNOWN', message: 'lost' })],
  ])('%s: the click, caller-run and key bands carry no error, and no log line says failed', async (_label, lost) => {
    const warn = vi.spyOn(console, 'warn').mockImplementation(() => {})
    register({ id: 'send', title: () => 'Send', run: () => Promise.reject(lost()) })
    fireAndForget('send')
    reportClickFailure('own', lost())
    runFromKey('send', {}, key)
    runAutomatic('send')
    // Only this file's lines: a module it loads may warn on its own.
    const lines = () => warn.mock.calls.map(([line]) => String(line)).filter(line => line.startsWith('[commands]'))
    await vi.waitFor(() => expect(lines()).toHaveLength(4))
    const bands = keyFailures().map(f => [f.key, f.commandId, f.message])
    expect(bands).toHaveLength(3)
    expect(bands).toEqual(expect.arrayContaining([[null, 'own', null], [null, 'send', null], ['Ctrl+K', 'send', null]]))
    for (const line of lines()) {
      expect(line).toContain('no answer')
      expect(line).not.toContain('failed')
    }
  })

  it('a refusal of the daemon is still a failure with its text', () => {
    vi.spyOn(console, 'warn').mockImplementation(() => {})
    reportClickFailure('own', new BusCommandError({ code: 'CONFLICT', message: 'taken' }))
    expect(keyFailures()[0].message).toBe('CONFLICT: taken')
  })

  it('a lost answer the command declares expected (quietKeyFailures) shows no band', async () => {
    const warn = vi.spyOn(console, 'warn').mockImplementation(() => {})
    register({ id: 'send', title: () => 'Send', quietKeyFailures: () => true, run: () => Promise.reject(new OutcomeUnknownError('connection lost')) })
    runFromKey('send', {}, key)
    await vi.waitFor(() => expect(warn).toHaveBeenCalledWith(expect.stringContaining("'send'"), expect.anything()))
    expect(keyFailures()).toEqual([])
  })
})

describe('runAutomatic (nobody acted — failure-reporting rule c)', () => {
  it('runs with the human mark; a throw and a reject are only warned — no band', async () => {
    const warn = vi.spyOn(console, 'warn').mockImplementation(() => {})
    const spy = vi.fn()
    register({ id: 'ok', title: () => 'ok', run: spy })
    register({ id: 'boom', title: () => 'Boom', run: () => { throw new Error('nope') } })
    register({ id: 'later', title: () => 'Later', run: () => Promise.reject('refused') })
    runAutomatic('ok', { a: 1 })
    expect(spy).toHaveBeenCalledWith({ a: 1 }, { human: true })
    runAutomatic('boom')
    runAutomatic('later')
    await vi.waitFor(() => expect(warn).toHaveBeenCalledWith("[commands] 'later' failed (async):", 'refused'))
    expect(warn).toHaveBeenCalledWith("[commands] 'boom' failed:", expect.any(Error))
    expect(keyFailures()).toEqual([])
  })
})

describe('runFromKey (key-run failure band — failure-reporting rule a)', () => {
  const key = (over: Partial<KeyContext> = {}): KeyContext => ({
    key: 'ctrl+k',
    area: 'global',
    args: {},
    target: null,
    areaElement: document,
    repeat: false,
    ...over,
  })

  it('passes the args with the human mark and the key context', () => {
    const spy = vi.fn()
    register({ id: 'x', title: () => 'x', run: spy })
    const ctx = key()
    runFromKey('x', { a: 1 }, ctx)
    expect(spy).toHaveBeenCalledWith({ a: 1 }, { human: true, key: ctx })
    expect(keyFailures()).toEqual([])
  })

  it('a synchronous throw shows a band holding the key label, the command id and the error, plus a warn line', () => {
    const warn = vi.spyOn(console, 'warn').mockImplementation(() => {})
    register({ id: 'boom', title: () => 'Boom', run: () => { throw new Error('nope') } })
    expect(() => runFromKey('boom', {}, key())).not.toThrow()
    expect(keyFailures()).toEqual([expect.objectContaining({ key: 'Ctrl+K', commandId: 'boom', message: 'nope' })])
    expect(warn).toHaveBeenCalled()
  })

  it('an async reject shows the band too', async () => {
    vi.spyOn(console, 'warn').mockImplementation(() => {})
    register({ id: 'later', title: () => 'Later', run: () => Promise.reject('refused') })
    runFromKey('later', {}, key())
    await vi.waitFor(() => expect(keyFailures()).toHaveLength(1))
    expect(keyFailures()[0].message).toBe('refused')
  })

  it('one band per key and command: a repeat replaces its text; another key adds one', () => {
    vi.spyOn(console, 'warn').mockImplementation(() => {})
    let n = 0
    register({ id: 'boom', title: () => 'Boom', run: () => { throw new Error(`n${++n}`) } })
    runFromKey('boom', {}, key())
    runFromKey('boom', {}, key({ repeat: true }))
    expect(keyFailures().map(f => f.message)).toEqual(['n2'])
    runFromKey('boom', {}, key({ key: 'f2' }))
    expect(keyFailures().map(f => f.key)).toEqual(['Ctrl+K', 'F2'])
  })

  it('a failure the command declares expected (quietKeyFailures) keeps only the warn line; others still show', async () => {
    const warn = vi.spyOn(console, 'warn').mockImplementation(() => {})
    register({
      id: 'agent.interrupt',
      title: () => 'Interrupt',
      quietKeyFailures: err => err === 'turn not opened',
      run: args => Promise.reject(args?.why),
    })
    runFromKey('agent.interrupt', { why: 'turn not opened' }, key())
    await vi.waitFor(() => expect(warn).toHaveBeenCalled())
    expect(keyFailures()).toEqual([])
    runFromKey('agent.interrupt', { why: 'agentId is empty' }, key())
    await vi.waitFor(() => expect(keyFailures()).toHaveLength(1))
  })
})
