import { afterEach, describe, expect, it, vi } from 'vitest'

vi.mock('../../api/clientFactory', () => ({ agentClient: {} }))

import { focusEntryTrigger } from './useLibraryTriggers'

afterEach(() => {
  document.body.replaceChildren()
})

describe('focusEntryTrigger — the slot getting the focus re-fetches (ADR-0426)', () => {
  it('fires when the focus comes from outside the slot, not when it moves inside it', () => {
    const outside = document.createElement('button')
    const slot = document.createElement('div')
    const a = document.createElement('button')
    const b = document.createElement('button')
    slot.append(a, b)
    document.body.append(outside, slot)
    const fire = vi.fn()
    const release = focusEntryTrigger(slot)(fire)
    outside.focus()
    a.focus()
    expect(fire).toHaveBeenCalledTimes(1)
    b.focus()
    expect(fire).toHaveBeenCalledTimes(1)
    outside.focus()
    b.focus()
    expect(fire).toHaveBeenCalledTimes(2)
    release()
    outside.focus()
    a.focus()
    expect(fire).toHaveBeenCalledTimes(2)
  })
})
