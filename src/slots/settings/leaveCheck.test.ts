// leaveCheck — the settings panels' registry (one entry per slot id, removed only by its own unregister while it is still the entry) and
// `confirmLeave` without the prompt: when a leave is asked, what it read, and how it settles. The prompt itself: `LeavePrompt.test`.

import { afterEach, describe, expect, it, vi } from 'vitest'

import type { WaitOutcome } from '../../components/ui/daemonWait'
import { askedLeave, confirmLeave, register, registrationOf, type Registration } from './leaveCheck'

function registration(o: { pending?: boolean; runs?: Promise<WaitOutcome>[]; commit?: () => void } = {}): Registration {
  return {
    commit: o.commit ?? (() => {}),
    hasPendingEdits: () => o.pending ?? false,
    inFlight: () => o.runs ?? [],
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
    const run = new Promise<WaitOutcome>(() => {})
    unregisters.push(register('s1', registration({ runs: [run] })))
    void confirmLeave(['s1'])
    expect(askedLeave()!.entries[0].runs).toEqual([run])
  })

  // ADR-0548 decision 4: a key leaves without a blur.
  it('sends what is typed in the slots being left first, and waits for that send; a slot that stays sends nothing', () => {
    const runs: Promise<WaitOutcome>[] = []
    const stays = vi.fn()
    unregisters.push(register('s1', registration({ runs, commit: () => runs.push(new Promise(() => {})) })))
    unregisters.push(register('other', registration({ commit: stays })))
    void confirmLeave(['s1'])
    expect(askedLeave()!.entries[0].runs).toHaveLength(1)
    expect(stays).not.toHaveBeenCalled()
  })

  it('lists the asked slots in registration order — a replacing registration goes last', () => {
    unregisters.push(register('a', registration({ pending: true })))
    unregisters.push(register('b', registration({ pending: true })))
    unregisters.push(register('a', registration({ pending: true })))
    void confirmLeave(['a', 'b', 'c'])
    expect(askedLeave()!.entries.map(entry => entry.slotId)).toEqual(['b', 'a'])
  })

  // T-283: a key closes the slot before anything blurs the field whose edit is sent on blur.
  describe('a text field with the focus', () => {
    /** Slot `slotId`'s frame holding a focused field whose blur admits `run`. */
    function focusedField(slotId: string, run: Promise<WaitOutcome>) {
      const frame = document.createElement('div')
      frame.className = 'engram-slot-frame'
      frame.dataset.slotId = slotId
      const field = document.createElement('input')
      frame.append(field)
      document.body.append(frame)
      const runs: Promise<WaitOutcome>[] = []
      field.addEventListener('blur', () => runs.push(run))
      field.focus()
      expect(document.activeElement).toBe(field)
      return { field, runs }
    }
    afterEach(() => document.body.replaceChildren())
    const run = new Promise<WaitOutcome>(() => {})

    it('inside a panel being left is blurred before the runs are read, and kept for the focus return', () => {
      const { field, runs } = focusedField('s1', run)
      unregisters.push(register('s1', { ...registration(), inFlight: () => [...runs] }))
      void confirmLeave(['s1'])
      expect(askedLeave()?.entries[0].runs).toEqual([run])
      expect(askedLeave()?.field).toBe(field)
    })

    // The command may still leave the panel where it is (cancelled later, refused by the shell, shown elsewhere instead).
    it('inside a clean panel has the focus again once the leave is let go on unasked', async () => {
      const { field, runs } = focusedField('s1', run)
      unregisters.push(register('s1', registration()))
      await expect(confirmLeave(['s1'])).resolves.toBe(true)
      expect(document.activeElement).toBe(field)
      expect(runs).toHaveLength(1)
    })

    it.each([
      ['another slot', ['s2']],
      ['no slot with a registration', ['s1']],
    ])('is left alone when the leave is of %s', async (_what, slots) => {
      const { field, runs } = focusedField('s1', run)
      if (slots[0] === 's2') unregisters.push(register('s1', registration()))
      await expect(confirmLeave(slots)).resolves.toBe(true)
      expect(document.activeElement).toBe(field)
      expect(runs).toEqual([])
    })
  })

  it('only the listed slots count', async () => {
    unregisters.push(register('other', registration({ pending: true })))
    unregisters.push(register('s1', registration()))
    await expect(confirmLeave(['s1'])).resolves.toBe(true)
  })
})
