
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'

import { __resetRegistryForTest, getCommand, list, register, run, runAsHuman } from './registry'
import { askedLeave, register as registerPanel, type Registration } from '../slots/settings/leaveCheck'

beforeEach(() => {
  __resetRegistryForTest()
})

afterEach(() => {
  vi.restoreAllMocks()
})

describe('command registry (ADR-0055)', () => {
  it('register + run: calls the handler and passes the return value through as is', () => {
    register({ id: 'a.b', title: () => 'A B', run: () => 42 })
    expect(run('a.b')).toBe(42)
  })

  it('run (unknown id): throws clearly (not a silent no-op)', () => {
    expect(() => run('nope.nope')).toThrow(/unknown command id: 'nope\.nope'/)
  })

  it('arguments = passed as a single object bag (not variadic)', () => {
    const spy = vi.fn((args?: Record<string, unknown>) => args?.theme)
    register({ id: 'demo.theme', title: () => 'set', run: spy })
    const result = run('demo.theme', { theme: 'light', extra: 1 })
    expect(spy).toHaveBeenCalledTimes(1)
    expect(spy).toHaveBeenCalledWith({ theme: 'light', extra: 1 })
    expect(result).toBe('light')
  })

  it('run with a context: the handler receives it after the arguments; without one it receives only the arguments', () => {
    const seen: unknown[][] = []
    register({ id: 'x.ctx', title: () => 'ctx', run: (...a: unknown[]) => seen.push(a) })
    run('x.ctx', { a: 1 }, { requestId: 'req-1' })
    run('x.ctx', { a: 2 })
    expect(seen).toEqual([[{ a: 1 }, { requestId: 'req-1' }], [{ a: 2 }]])
  })

  it('run (no args): the handler receives undefined', () => {
    const spy = vi.fn(() => 'ok')
    register({ id: 'x', title: () => 'x', run: spy })
    run('x')
    expect(spy).toHaveBeenCalledWith(undefined)
  })

  it('a handler returning a Promise: run returns that Promise as is (awaitable)', async () => {
    register({ id: 'async.cmd', title: () => 'async', run: () => Promise.resolve('done') })
    const result = run('async.cmd')
    expect(result).toBeInstanceOf(Promise)
    await expect(result as Promise<string>).resolves.toBe('done')
  })

  it('duplicate id: warns but registers anyway (the last one wins)', () => {
    const warn = vi.spyOn(console, 'warn').mockImplementation(() => {})
    register({ id: 'dup', title: () => 'first', run: () => 1 })
    register({ id: 'dup', title: () => 'second', run: () => 2 })
    expect(warn).toHaveBeenCalledOnce()
    expect(warn.mock.calls[0][0]).toContain("'dup'")
    expect(run('dup')).toBe(2)
  })

  it('list: returns a metadata snapshot of the registered commands (excluding the run function)', () => {
    register({ id: 'c1', title: () => 'C1', category: 'cat', run: () => {} })
    register({ id: 'c2', title: () => 'C2', run: () => {} })
    const items = list()
    expect(items).toHaveLength(2)
    const c1 = items.find(i => i.id === 'c1')!
    expect(c1).toEqual({ id: 'c1', title: 'C1', category: 'cat' })
    expect('run' in c1).toBe(false)
    const c2 = items.find(i => i.id === 'c2')!
    expect(c2.category).toBeUndefined()
  })

  it('list: an empty registry gives an empty array', () => {
    expect(list()).toEqual([])
  })

  // ★help must be carried in the projection for there to be a way onto the bus★ (TRD §6 Step 4): the shell unfolds this value into a catalog entry
  //   and puts it on the daemon registry. If missing, only the name is registered and a caller that finds it has no material to fill the arguments (ADR-0156).
  it('list: carries help as is (undefined when absent)', () => {
    const help = {
      summary: 'Changes the theme',
      effect: 'write' as const,
      args: { theme: { type: 'string' as const } },
    }
    register({ id: 'demo.theme', title: () => 'set', help, run: () => {} })
    register({ id: 'local.only', title: () => 'local', run: () => {} })

    const items = list()
    expect(items.find(i => i.id === 'demo.theme')!.help).toEqual(help)
    expect(items.find(i => i.id === 'local.only')!.help).toBeUndefined()
  })

  // ★The snapshot contract breaks most easily at the help field★: with value fields alone a shallow copy was enough, but
  //   help is two levels of object (args → enum array), so handing it over as is lets a consumer directly edit a registered command.
  //   toEqual alone passes even with an alias, so we measure by **re-reading after tampering**.
  it('list/getCommand: help is a copy, so a consumer changing it does not change the registry', () => {
    register({
      id: 'demo.theme',
      title: () => 'set',
      help: {
        summary: 'original',
        effect: 'write',
        args: { theme: { type: 'string', enum: ['dark'] } },
        required: ['theme'],
        agentArgs: ['theme'],
      },
      run: () => {},
    })

    const leaked = list().find(i => i.id === 'demo.theme')!.help!
    leaked.summary = 'tampered'
    leaked.effect = 'read'
    leaked.args!.theme.type = 'number'
    leaked.args!.theme.enum!.push('intruder')
    leaked.required!.push('ghost')
    leaked.agentArgs!.push('ghost')
    const viaGet = getCommand('demo.theme')!.help!
    viaGet.summary = 'tampered via get'
    viaGet.args!.theme.description = 'intruder'

    const fresh = list().find(i => i.id === 'demo.theme')!.help!
    expect(fresh.summary).toBe('original')
    expect(fresh.effect).toBe('write')
    expect(fresh.args!.theme).toEqual({ type: 'string', enum: ['dark'] })
    expect(fresh.required).toEqual(['theme'])
    expect(fresh.agentArgs).toEqual(['theme'])
  })

  it('getCommand: returns a copy → tampering with cmd.run does not leak into the registry (FIX-C)', () => {
    register({ id: 'guarded', title: () => 'g', run: () => 'original' })
    getCommand('guarded')!.run = () => 'hijacked'
    expect(run('guarded')).toBe('original')
    expect(getCommand('guarded')!.id).toBe('guarded')
    expect(getCommand('missing')).toBeUndefined()
  })
})

// ── humanOnly — a door closed on the caller axis (2026-09-08) ─────────────────────────
//
// One registry entry serves both the human menu and the LLM surface. An action that must be open to only one of the two cannot be
// told apart by `when` (`when` does not know the caller, and neither entry point reads it) — so the entry point was split in two, and this section
// is the place that measures that split.
describe('humanOnly gate', () => {
  it('run (LLM entry point): throws carrying the reason and does not call the handler', () => {
    const spy = vi.fn(() => 'ran')
    register({ id: 'closed.door', title: () => 'c', humanOnly: 'a door a human must pass', run: spy })
    expect(() => run('closed.door')).toThrow(/a door a human must pass/)
    expect(spy).not.toHaveBeenCalled()
  })

  it('runAsHuman (human entry point): runs the same entry as is', () => {
    const spy = vi.fn(() => 'ran')
    register({ id: 'closed.door', title: () => 'c', humanOnly: 'a door a human must pass', run: spy })
    expect(runAsHuman('closed.door')).toBe('ran')
    expect(spy).toHaveBeenCalledTimes(1)
  })

  it('for an entry without humanOnly, the two entry points are the same', () => {
    register({ id: 'open.door', title: () => 'o', run: () => 'ran' })
    expect(run('open.door')).toBe('ran')
    expect(runAsHuman('open.door')).toBe('ran')
  })

  // ADR-0456: the human mark comes only from the human entry point — the LLM entry point passes the caller's context as is.
  it('runAsHuman passes the human mark; run passes only the context it was given', () => {
    const spy = vi.fn()
    register({ id: 'mark.door', title: () => 'm', run: spy })
    runAsHuman('mark.door', { a: 1 })
    expect(spy).toHaveBeenLastCalledWith({ a: 1 }, { human: true })
    run('mark.door', { a: 1 })
    expect(spy).toHaveBeenLastCalledWith({ a: 1 })
    run('mark.door', { a: 1 }, { requestId: 'r1' })
    expect(spy).toHaveBeenLastCalledWith({ a: 1 }, { requestId: 'r1' })
  })

  it('run drops a human mark its caller claims (the entry `__engramCmd.run` exposes)', () => {
    const spy = vi.fn()
    register({ id: 'mark.door', title: () => 'm', run: spy })
    run('mark.door', { a: 1 }, { human: true, requestId: 'r1' })
    expect(spy).toHaveBeenLastCalledWith({ a: 1 }, { requestId: 'r1' })
    run('mark.door', { a: 1 }, { human: true })
    expect(spy).toHaveBeenLastCalledWith({ a: 1 }, {})
  })

  it('runAsHuman also throws on an unknown id (no silent no-op)', () => {
    expect(() => runAsHuman('nope.nope')).toThrow(/unknown command id/)
  })

  it('list: also gives the humanOnly reason (so it is known to be closed before calling)', () => {
    register({ id: 'closed.door', title: () => 'c', humanOnly: 'reason', run: () => 1 })
    register({ id: 'open.door', title: () => 'o', run: () => 1 })
    const items = list()
    expect(items.find(i => i.id === 'closed.door')!.humanOnly).toBe('reason')
    expect(items.find(i => i.id === 'open.door')!.humanOnly).toBeUndefined()
  })
})

// ── Key context — set by the human entry point for a key run, dropped by the LLM entry point (ADR-0505) ──
describe('key context', () => {
  const ctx = {
    key: 'ctrl+tab',
    area: 'global',
    args: {},
    target: null,
    areaElement: document,
    repeat: false,
  }

  it('runAsHuman with a key context passes it beside the human mark', () => {
    const spy = vi.fn()
    register({ id: 'k.door', title: () => 'k', run: spy })
    runAsHuman('k.door', { a: 1 }, ctx)
    expect(spy).toHaveBeenLastCalledWith({ a: 1 }, { human: true, key: ctx })
  })

  it('run drops a key context its caller claims', () => {
    const spy = vi.fn()
    register({ id: 'k.door', title: () => 'k', run: spy })
    run('k.door', { a: 1 }, { key: ctx, requestId: 'r1' })
    expect(spy).toHaveBeenLastCalledWith({ a: 1 }, { requestId: 'r1' })
  })

  it('getCommand copies requires, so a consumer changing it does not change the registry', () => {
    register({ id: 'r.door', title: () => 'r', requires: ['view'], run: () => {} })
    ;(getCommand('r.door')!.requires as string[]).push('evil')
    expect(getCommand('r.door')!.requires).toEqual(['view'])
  })
})

// ADR-0512: the in-page leave seam — `runAsHuman` asks it (through the real `confirmLeave`) for commands that declare `leaves`.
describe('runAsHuman — the in-page leave seam (ADR-0512)', () => {
  const dirty: Registration = {
    hasPendingEdits: () => true,
    patch: () => ({ relay: 'https://r' }),
    inFlight: () => [],
    save: async () => ({ outcome: 'ok' }),
  }
  let unregister: () => void = () => {}
  beforeEach(() => {
    unregister = registerPanel('s1', dirty)
  })
  afterEach(() => {
    askedLeave()?.settle(false)
    unregister()
  })

  it('a command without leaves runs and returns synchronously, as before', () => {
    register({ id: 'plain', title: () => 'plain', run: () => 7 })
    expect(runAsHuman('plain')).toBe(7)
  })

  it('a declaring command waits for the seam and runs with the arguments leaves resolved before it', async () => {
    const ran = vi.fn((args?: Record<string, unknown>) => args?.target)
    register({ id: 'leave', title: () => 'leave', leaves: () => ({ slots: ['s1'], args: { target: 'resolved' } }), run: ran })
    const result = runAsHuman('leave', { target: 'given' })
    expect(result).toBeInstanceOf(Promise)
    await vi.waitFor(() => expect(askedLeave()).not.toBeNull())
    expect(ran).not.toHaveBeenCalled()
    askedLeave()!.settle(true)
    await expect(result).resolves.toBe('resolved')
    expect(ran).toHaveBeenCalledWith({ target: 'resolved' }, { human: true })
  })

  // ADR-0505: a key run of a leave command asks like a click, and the run still gets its key context.
  it('a key run of a declaring command waits for the seam and keeps its key context', async () => {
    const key = { key: 'ctrl+w', area: 'global', args: {}, target: null, areaElement: document, repeat: false }
    const ran = vi.fn()
    register({ id: 'leave', title: () => 'leave', leaves: () => ({ slots: ['s1'], args: { target: 'resolved' } }), run: ran })
    const result = runAsHuman('leave', {}, key)
    await vi.waitFor(() => expect(askedLeave()).not.toBeNull())
    expect(ran).not.toHaveBeenCalled()
    askedLeave()!.settle(true)
    await result
    expect(ran).toHaveBeenCalledExactlyOnceWith({ target: 'resolved' }, { human: true, key })
  })

  it('Cancel resolves undefined (not a rejection) and the command never runs', async () => {
    const ran = vi.fn()
    register({ id: 'leave', title: () => 'leave', leaves: args => ({ slots: ['s1'], args: args ?? {} }), run: ran })
    const result = runAsHuman('leave', {})
    await vi.waitFor(() => expect(askedLeave()).not.toBeNull())
    askedLeave()!.settle(false)
    await expect(result).resolves.toBeUndefined()
    expect(ran).not.toHaveBeenCalled()
  })

  it('leaves answering null runs the command with the arguments given, without asking', async () => {
    const ran = vi.fn(() => 'done')
    register({ id: 'leave', title: () => 'leave', leaves: () => null, run: ran })
    await expect(runAsHuman('leave', { a: 1 }) as Promise<unknown>).resolves.toBe('done')
    expect(ran).toHaveBeenCalledWith({ a: 1 }, { human: true })
    expect(askedLeave()).toBeNull()
  })

  it('run (agents, the bus) never reads leaves and never asks', () => {
    const leaves = vi.fn(() => ({ slots: ['s1'], args: {} }))
    register({ id: 'leave', title: () => 'leave', leaves, run: () => 'ran' })
    expect(run('leave', { a: 1 })).toBe('ran')
    expect(leaves).not.toHaveBeenCalled()
    expect(askedLeave()).toBeNull()
  })
})
