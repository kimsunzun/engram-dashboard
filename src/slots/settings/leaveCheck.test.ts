// leaveCheck — the pending-edits registry (one entry per slot id, removed only by its own unregister while it is still the entry) and
// `confirmLeave` without the prompt: when a leave is asked, what it read, and how it settles. The prompt itself: `LeavePrompt.test`.

import { afterEach, describe, expect, it } from 'vitest'

import type { RunResult } from '../../components/ui/daemonWait'
import { askedLeave, confirmLeave, register, registrationOf, type Registration } from './leaveCheck'

function registration(o: { pending?: boolean; runs?: Promise<RunResult>[] } = {}): Registration {
  return {
    hasPendingEdits: () => o.pending ?? false,
    patch: () => (o.pending ? { port: '1' } : {}),
    inFlight: () => o.runs ?? [],
    save: async () => ({ outcome: 'ok' }),
  }
}

describe('leaveCheck registry', () => {
  it('a registration is found under its slot id until its unregister runs', () => {
    const reg = registration()
    const unregister = register('slot-a', reg)
    expect(registrationOf('slot-a')).toBe(reg)
    expect(registrationOf('slot-b')).toBeUndefined()
    unregister()
    expect(registrationOf('slot-a')).toBeUndefined()
  })

  it("an earlier mount's unregister never removes a later mount's registration", () => {
    const first = registration()
    const second = registration()
    const unregisterFirst = register('slot-a', first)
    const unregisterSecond = register('slot-a', second)
    expect(registrationOf('slot-a')).toBe(second)
    unregisterFirst()
    expect(registrationOf('slot-a')).toBe(second)
    unregisterSecond()
    expect(registrationOf('slot-a')).toBeUndefined()
  })

  it('registrations of different slots are separate', () => {
    const a = registration()
    const b = registration()
    const unregisterA = register('slot-a', a)
    const unregisterB = register('slot-b', b)
    unregisterA()
    expect(registrationOf('slot-b')).toBe(b)
    unregisterB()
  })
})

describe('confirmLeave', () => {
  const unregisters: Array<() => void> = []
  afterEach(() => {
    askedLeave()?.settle(false)
    for (const unregister of unregisters.splice(0)) unregister()
  })

  it('no registration, or only clean ones, resolves true at once without asking', async () => {
    unregisters.push(register('clean', registration()))
    await expect(confirmLeave(['clean', 'nobody'])).resolves.toBe(true)
    expect(askedLeave()).toBeNull()
  })

  it('a pending edit asks; the leave resolves with the first settle only', async () => {
    unregisters.push(register('s1', registration({ pending: true })))
    const answer = confirmLeave(['s1'])
    const asked = askedLeave()!
    expect(asked.entries.map(entry => entry.slotId)).toEqual(['s1'])
    asked.settle(false)
    asked.settle(true)
    await expect(answer).resolves.toBe(false)
    expect(askedLeave()).toBeNull()
  })

  it('a run in flight asks even with nothing pending, and the leave keeps the runs read at the call', () => {
    const run = new Promise<RunResult>(() => {})
    unregisters.push(register('s1', registration({ runs: [run] })))
    void confirmLeave(['s1'])
    expect(askedLeave()!.entries[0].runs).toEqual([run])
  })

  it('lists the asked slots in registration order — a replacing registration goes last', () => {
    unregisters.push(register('a', registration({ pending: true })))
    unregisters.push(register('b', registration({ pending: true })))
    unregisters.push(register('a', registration({ pending: true })))
    void confirmLeave(['a', 'b', 'c'])
    expect(askedLeave()!.entries.map(entry => entry.slotId)).toEqual(['b', 'a'])
  })

  it('only the listed slots count', async () => {
    unregisters.push(register('other', registration({ pending: true })))
    unregisters.push(register('s1', registration()))
    await expect(confirmLeave(['s1'])).resolves.toBe(true)
  })
})
