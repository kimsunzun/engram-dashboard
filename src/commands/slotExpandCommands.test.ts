// `slot.toggleExpand` and its slot menu row (ADR-0574): what it asks the shell, and on which slots the row stands with which text.

import { beforeEach, describe, expect, it, vi } from 'vitest'

const invoke = vi.hoisted(() => vi.fn(async (_cmd: string, _args?: unknown): Promise<unknown> => true))
vi.mock('@tauri-apps/api/core', () => ({ invoke, Channel: class {} }))
vi.mock('@tauri-apps/api/event', () => ({ listen: vi.fn(async () => vi.fn()) }))
vi.mock('../device/phone', () => ({ isPhone: () => device.phone }))
const device = vi.hoisted(() => ({ phone: false }))

import './slotExpandCommands'
import { SLOT_CONTENT_TYPES } from '../api/slotContentKinds'
import { run } from './registry'
import { buildSlotMenu, type SlotMenuCtx } from './slotMenu'
import { uuidOf } from './testing/uuidOf'

const [S1, V1] = ['s1', 'v1'].map(uuidOf)

const ID = 'slot.toggleExpand'
const row = (type: (typeof SLOT_CONTENT_TYPES)[number]) => buildSlotMenu(type).find(item => item.id === ID)

beforeEach(() => {
  invoke.mockClear()
  device.phone = false
})

describe('slot.toggleExpand', () => {
  it('asks the shell and answers what it did', async () => {
    expect(await run(ID, { viewId: V1, slotId: S1 })).toEqual({ expanded: true })
    expect(invoke).toHaveBeenCalledExactlyOnceWith('toggle_slot_expand', { viewId: V1, slotId: S1 })
    invoke.mockResolvedValueOnce(false)
    expect(await run(ID, { viewId: V1, slotId: S1 })).toEqual({ expanded: false })
  })

  it('needs both ids', async () => {
    await expect(run(ID, { viewId: V1 })).rejects.toThrow('slotId required')
    expect(invoke).not.toHaveBeenCalled()
  })

  it('stands in the slot menu of an agent and of an empty slot only, and not on a phone', () => {
    expect(SLOT_CONTENT_TYPES.filter(type => row(type) !== undefined).sort()).toEqual(['agent', 'empty'])
    device.phone = true
    expect(row('agent')).toBeUndefined()
  })

  it('says what a press will do, and is off in a tab of one slot', () => {
    const ctx = (state: Partial<SlotMenuCtx>): SlotMenuCtx => ({ viewId: V1, slotId: S1, ...state })
    const { label, enabled } = row('agent')!
    expect(label!(ctx({ expanded: false }))).toBe('Expand slot')
    expect(label!(ctx({ expanded: true }))).toBe('Collapse slot')
    expect(enabled!(ctx({ alone: false }))).toBe(true)
    expect(enabled!(ctx({ alone: true }))).toBe(false)
  })
})
