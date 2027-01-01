// `slot.closeOrTab`: which close it uses, on which window, and that a person is asked as by the closes it stands for. The preset draft
//   question through it = `components/preset/draftSurfaces.test.tsx`; its key = `keymap/defaultShortcuts.test.ts`.

import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'

vi.mock('@tauri-apps/api/core', () => ({ invoke: vi.fn(async () => undefined) }))
vi.mock('@tauri-apps/api/event', () => ({ listen: vi.fn(async () => vi.fn()) }))
vi.mock('../api/clientFactory', () => ({ agentClient: {} }))

import { invoke } from '@tauri-apps/api/core'

import './slotCloseCommands' // side-effect register
import type { LayoutNode } from '../api/layoutTypes'
import { t } from '../i18n'
import { askedLeave, register as registerPanel } from '../slots/settings/leaveCheck'
import { useViewStore } from '../store/viewStore'
import { getCommand, run, runAsHuman } from './registry'
import { uuidOf } from './testing/uuidOf'

const [S1, S2, S3, V0, V1, V7, V9] = ['s1', 's2', 's3', 'v0', 'v1', 'v7', 'v9'].map(uuidOf)

const POPUP = 'slot-popup-1'

const slot = (id: string): LayoutNode => ({ type: 'slot', id, content: { type: 'empty' } })
const split = (a: LayoutNode, b: LayoutNode): LayoutNode => ({ type: 'split', id: 'sp', dir: 'left_right', ratio: 0.5, a, b })

/** The shell's tabs by window label, and each tab's layout. */
function shellWith(windows: Record<string, string[]>, layouts: Record<string, LayoutNode>): void {
  vi.mocked(invoke).mockImplementation(async (cmd: string, args?: unknown) => {
    const given = args as { window?: string; viewId?: string } | undefined
    if (cmd === 'list_windows') return Object.keys(windows)
    if (cmd === 'list_tabs') {
      const tabs = windows[given!.window!]
      if (tabs === undefined) throw { code: 'CONFLICT', message: `window not found: ${given!.window}`, retry: 'never' }
      return { label: given!.window, tabs: tabs.map(id => ({ id, name: id, named: true, expanded: false })), active: tabs[0] }
    }
    if (cmd === 'get_view') {
      const layout = layouts[given!.viewId!]
      if (layout === undefined) throw `view not found: ${given!.viewId}`
      return { view_id: given!.viewId, layout }
    }
    return undefined
  })
}

const closeTab = vi.fn(async () => undefined)
const closeSlot = vi.fn(async () => undefined)
const origHash = window.location.hash

beforeEach(() => {
  vi.mocked(invoke).mockReset()
  closeTab.mockClear()
  closeSlot.mockClear()
  window.location.hash = '#/'
  useViewStore.setState({ windows: {}, layouts: {}, closeTab, closeSlot })
})
afterEach(() => {
  window.location.hash = origHash
})

describe('slot.closeOrTab', () => {
  it('one of several slots → closes that slot, not the tab', async () => {
    shellWith({ main: [V1] }, { [V1]: split(slot(S1), split(slot(S2), slot(S3))) })
    await expect(run('slot.closeOrTab', { viewId: V1, slotId: S2 })).resolves.toEqual({ target: 'slot' })
    expect(closeSlot).toHaveBeenCalledWith(V1, S2)
    expect(closeTab).not.toHaveBeenCalled()
  })

  it("the tab's only slot → closes that tab in this window, not the slot", async () => {
    shellWith({ main: [V0, V1] }, { [V1]: slot(S1) })
    await expect(run('slot.closeOrTab', { viewId: V1, slotId: S1 })).resolves.toEqual({ target: 'tab' })
    expect(closeTab).toHaveBeenCalledWith('main', V1)
    expect(closeSlot).not.toHaveBeenCalled()
  })

  // T-395: the shell takes the id in this spelling too, so a compare that misses it closes the slot and leaves the tab.
  it.each(['viewId', 'slotId'])("the tab's only slot, %s in capitals and braces → still closes the tab", async key => {
    shellWith({ main: [V0, V1] }, { [V1]: slot(S1) })
    const ids: Record<string, string> = { viewId: V1, slotId: S1 }
    await expect(run('slot.closeOrTab', { ...ids, [key]: `{${ids[key].toUpperCase()}}` })).resolves.toEqual({ target: 'tab' })
    expect(closeTab).toHaveBeenCalledWith('main', V1)
    expect(closeSlot).not.toHaveBeenCalled()
  })

  it('in a pop-out: its own tab closes there', async () => {
    window.location.hash = `#/popup?window=${POPUP}`
    shellWith({ main: [V0], [POPUP]: [V1] }, { [V1]: slot(S1) })
    await run('slot.closeOrTab', { viewId: V1, slotId: S1 })
    expect(closeTab).toHaveBeenCalledWith(POPUP, V1)
  })

  it("another window's tab (a bus call reaches one window) closes in the window that holds it", async () => {
    shellWith({ main: [V0], 'slot-popup-9': [V9], [POPUP]: [V1] }, { [V1]: slot(S1) })
    await run('slot.closeOrTab', { viewId: V1, slotId: S1 })
    expect(closeTab).toHaveBeenCalledWith(POPUP, V1)
  })

  it('a slot that is already gone never takes the tab: the slot left there stays', async () => {
    shellWith({ main: [V1] }, { [V1]: slot(S2) })
    closeSlot.mockRejectedValueOnce(new Error('slot not found (test)'))
    await expect(run('slot.closeOrTab', { viewId: V1, slotId: S1 })).rejects.toThrow('slot not found (test)')
    expect(closeTab).not.toHaveBeenCalled()
  })

  it('a tab that is gone, or a missing argument → throws, closing nothing', async () => {
    shellWith({ main: [V1] }, { [V1]: slot(S1) })
    await expect(run('slot.closeOrTab', { viewId: V7, slotId: S1 })).rejects.toThrow(`[slot.closeOrTab] view not found: ${V7}`)
    await expect(run('slot.closeOrTab', { slotId: S1 })).rejects.toThrow(/^\[slot\.closeOrTab\] viewId required/)
    await expect(run('slot.closeOrTab', { viewId: V1 })).rejects.toThrow(/^\[slot\.closeOrTab\] slotId required/)
    expect(closeSlot).not.toHaveBeenCalled()
    expect(closeTab).not.toHaveBeenCalled()
  })

  /** What the run by a person ends with, and whether its key would tell it. */
  async function told(): Promise<{ message: string; quiet: boolean }> {
    const err = await (runAsHuman('slot.closeOrTab', { viewId: V1, slotId: S1 }) as Promise<unknown>).then(
      () => new Error('it went through'),
      (e: unknown) => e as Error,
    )
    return { message: err.message, quiet: getCommand('slot.closeOrTab')!.quietKeyFailures!(err) }
  }

  it('what is closed already is no failure to tell: the tab, the slot, or the tab between the two looks', async () => {
    shellWith({ main: [V0] }, {})
    expect(await told()).toEqual({ message: `[slot.closeOrTab] view not found: ${V1}`, quiet: true })

    shellWith({ main: [V1] }, { [V1]: slot(S2) })
    closeSlot.mockRejectedValueOnce(`slot not found: ${S1}`)
    expect(await told()).toEqual({ message: `slot not found: ${S1}`, quiet: true })

    shellWith({ main: [V0] }, { [V1]: slot(S1) })
    expect(await told()).toEqual({ message: `[slot.closeOrTab] no window holds tab ${V1}`, quiet: true })
    expect(closeTab).not.toHaveBeenCalled()
  })

  it('a pop-out that is gone with its last tab: closed already too', async () => {
    window.location.hash = `#/popup?window=${POPUP}`
    shellWith({ main: [V0] }, { [V1]: slot(S1) })
    expect((await told()).quiet).toBe(true)
  })

  it('a tab another window took meanwhile is told to the person and stays; an agent closes it there', async () => {
    shellWith({ main: [V0], [POPUP]: [V1] }, { [V1]: slot(S1) })
    expect(await told()).toEqual({ message: t('tab.movedAway'), quiet: false })
    expect(closeTab).not.toHaveBeenCalled()
    await run('slot.closeOrTab', { viewId: V1, slotId: S1 })
    expect(closeTab).toHaveBeenCalledWith(POPUP, V1)
  })

  it('any other refusal is told as it is', async () => {
    shellWith({ main: [V1] }, { [V1]: split(slot(S1), slot(S2)) })
    closeSlot.mockRejectedValueOnce(new Error('refused (test)'))
    expect(await told()).toEqual({ message: 'refused (test)', quiet: false })
  })

  // ADR-0512: both closes take the slot's settings panel off the page.
  it.each([
    ['the slot', split(slot(S1), slot(S2)), closeSlot, [V1, S1]],
    ['the tab', slot(S1), closeTab, ['main', V1]],
  ] as const)('unsaved settings: a person is asked before %s closes, Cancel keeps it; an agent is not asked', async (_what, layout, spy, sent) => {
    shellWith({ main: [V1] }, { [V1]: layout })
    const unregister = registerPanel(S1, { commit: () => {}, hasPendingEdits: () => true, inFlight: () => [] })
    try {
      const cancelled = runAsHuman('slot.closeOrTab', { viewId: V1, slotId: S1 }) as Promise<unknown>
      await vi.waitFor(() => expect(askedLeave()?.entries.map(entry => entry.slotId)).toEqual([S1]))
      askedLeave()!.settle(false)
      await cancelled
      expect(spy).not.toHaveBeenCalled()

      const going = runAsHuman('slot.closeOrTab', { viewId: V1, slotId: S1 }) as Promise<unknown>
      await vi.waitFor(() => expect(askedLeave()).not.toBeNull())
      askedLeave()!.settle(true)
      await going
      expect(spy).toHaveBeenCalledTimes(1)
      expect(spy).toHaveBeenCalledWith(...sent)

      await run('slot.closeOrTab', { viewId: V1, slotId: S1 })
      expect(spy).toHaveBeenCalledTimes(2)
      expect(askedLeave()).toBeNull()
    } finally {
      askedLeave()?.settle(false)
      unregister()
    }
  })
})
