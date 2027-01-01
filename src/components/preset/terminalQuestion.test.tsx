// The question before a plain terminal is closed with something running in it (ADR-0603 decision 3): who is asked about what, over the shell's answer, through the
//   commands and the dialog. Which terminals leave and which are busy is the shell's and the daemon's to say (`terminals_leaving`).

import { act, cleanup, fireEvent, render, screen } from '@testing-library/react'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'

const shell = vi.hoisted(() => ({
  calls: [] as [string, unknown][],
  /** The answer to `terminals_leaving`. */
  leaving: null as unknown as (scope: unknown) => Promise<{ leaving: string[]; busy: string[] }>,
}))
vi.mock('@tauri-apps/api/core', () => ({
  Channel: class {},
  invoke: async (cmd: string, args?: Record<string, unknown>) => {
    if (cmd === 'terminals_leaving') return shell.leaving(args!.scope)
    shell.calls.push([cmd, args])
    if (cmd === 'window_control') return { close: 'closed' }
    return undefined
  },
}))
vi.mock('@tauri-apps/api/event', () => ({ listen: vi.fn(async () => vi.fn()) }))
vi.mock('../../api/clientFactory', () => ({
  agentClient: { spawnAgent: async () => ({ agent: { id: 'a1' }, notices: [], noticeToken: null, noticesChanged: false }) },
  getAgentClient: vi.fn(),
}))
vi.mock('../../api/localOs', () => ({ pickFolder: async () => 'C:/x' }))

import '../../commands/slotCommands'
import '../../commands/slotContentCommands'
import '../../commands/tabCommands'
import { run, runAsHuman } from '../../commands/registry'
import { setLanguage } from '../../i18n'
import { useAgentStore } from '../../store/agentStore'
import { useMonitoringPickerStore } from '../../store/monitoringPickerStore'
import AgentMonitoringPicker from '../slot/AgentMonitoringPicker'
import { ConfirmDialog } from '../ui/ConfirmDialog'
import { resetModalCloseForTest } from '../ui/modalStack'
import { closeAsking, giveUpClose, tabCanvas } from './draftClose'
import DraftQuestionHost from './DraftQuestionHost'
import { addBinding, resetDraftViewsForTest } from './draftViews'

globalThis.ResizeObserver ||= class {
  observe() {}
  unobserve() {}
  disconnect() {}
} as unknown as typeof ResizeObserver

const AT = { viewId: 'v1', slotId: 's1' }
const SLOT = { type: 'slot', view_id: 'v1', slot_id: 's1' }
const dialog = () => screen.queryByRole('alertdialog')
const settled = () => act(() => new Promise(resolve => setTimeout(resolve, 0)))
const answer = async (what: 'confirm' | 'cancel') => {
  fireEvent.click(screen.getByTestId(`terminal-close-${what}`))
  await settled()
}
const busy = (...ids: string[]) => {
  const look = vi.fn(async (_scope: unknown) => ({ leaving: ids, busy: ids }))
  shell.leaving = look
  return look
}

beforeEach(() => {
  shell.calls = []
  shell.leaving = () => Promise.resolve({ leaving: ['t1'], busy: [] })
  resetModalCloseForTest()
  document.body.innerHTML = `
    <div data-testid="tab-canvas" data-view-id="v1">
      <div class="engram-slot-frame" data-slot-id="s1" data-slot-terminal="t1"></div>
      <div class="engram-slot-frame" data-slot-id="s2"></div>
    </div>
    <div data-testid="tab-canvas" data-view-id="v2"><div class="engram-slot-frame" data-slot-id="s3"></div></div>`
  render(<DraftQuestionHost />)
})
afterEach(() => {
  act(giveUpClose)
  cleanup()
  setLanguage('en')
  window.location.hash = ''
  document.body.innerHTML = ''
  vi.restoreAllMocks()
})

describe('the question', () => {
  it('something runs: it is asked once, [Cancel] is the default and keeps the slot, [Close] closes it', async () => {
    const look = busy('t1')
    const first = runAsHuman('slot.close', AT)
    await settled()
    expect(look.mock.calls).toEqual([[SLOT]])
    expect(dialog()!.textContent).toContain('Close the terminal?')
    expect(dialog()!.textContent).toContain('The program running in it will be ended.')
    expect(document.activeElement).toBe(screen.getByTestId('terminal-close-cancel'))
    await answer('cancel')
    expect([await first, shell.calls, dialog()]).toEqual([undefined, [], null])

    resetModalCloseForTest()
    const second = runAsHuman('slot.close', AT)
    await settled()
    await answer('confirm')
    await second
    expect(shell.calls).toEqual([['close_slot', AT]])
    expect(dialog()).toBeNull()
  })

  it('in Korean, and for several at once', async () => {
    setLanguage('ko')
    busy('t1')
    void runAsHuman('slot.close', AT)
    await settled()
    expect(dialog()!.textContent).toBe('터미널을 닫을까요?실행 중인 프로그램이 종료됩니다.취소닫기') // hangul-ok
    await answer('cancel')
    resetModalCloseForTest()
    act(() => setLanguage('en'))
    busy('t1', 't2')
    void runAsHuman('tab.close', { window: 'main', view: 'v1' })
    await settled()
    expect(dialog()!.textContent).toContain('Close 2 terminals?')
  })

  it('nothing runs: it closes unasked', async () => {
    await runAsHuman('slot.close', AT)
    expect([shell.calls, dialog()]).toEqual([[['close_slot', AT]], null])
  })

  it('no word from the shell counts as busy, but for a slot that is gone: the close says so itself', async () => {
    const warn = vi.spyOn(console, 'warn').mockImplementation(() => {})
    shell.leaving = () => Promise.reject('the layout lock is poisoned')
    void runAsHuman('slot.close', AT)
    await settled()
    expect(dialog()).not.toBeNull()
    await answer('cancel')
    shell.leaving = () => Promise.reject('slot not found: s1')
    await runAsHuman('slot.close', AT)
    expect([shell.calls, warn.mock.calls.length]).toEqual([[['close_slot', AT]], 2])
  })
})

describe('where it is asked', () => {
  it.each<[string, () => unknown, unknown]>([
    ['the slot is emptied', () => runAsHuman('slot.empty', AT), SLOT],
    ['the slot is filled by a key', () => runAsHuman('slot.fill.usage', AT), SLOT],
    ['the slot gets other content', () => runAsHuman('layout.setSlotContent', { ...AT, content: { type: 'agent_list' } }), SLOT],
    ['its tab is closed', () => runAsHuman('tab.close', { window: 'main', view: 'v1' }), { type: 'tab', view_id: 'v1' }],
    ['the tab ✕ is pressed', () => closeAsking(tabCanvas('v1'), () => void shell.calls.push(['closed', undefined])), { type: 'tab', view_id: 'v1' }],
  ])('%s', async (_how, act_, scope) => {
    const look = busy('t1')
    const done = act_()
    await settled()
    expect(look.mock.calls).toEqual([[scope]])
    expect(shell.calls).toEqual([])
    await answer('confirm')
    await done
    expect(shell.calls).toHaveLength(1)
  })

  it("a pop-out's ✕; main's only hides", async () => {
    const look = busy('t1')
    window.location.hash = '#/popup?window=slot-popup-2'
    const done = runAsHuman('window.close', { window: 'slot-popup-2' })
    await settled()
    expect(look.mock.calls).toEqual([[{ type: 'window', window: 'slot-popup-2' }]])
    await answer('cancel')
    expect([await done, shell.calls]).toEqual([{ outcome: null }, []])
    window.location.hash = ''
    await runAsHuman('window.close', { window: 'main' })
    expect([look.mock.calls.length, shell.calls.length]).toEqual([1, 1])
  })

  it('an agent chosen for the slot: [Cancel] assigns nothing, [Close] does', async () => {
    useAgentStore.setState({ agents: [{ id: 'a1', cwd: 'C:/x', status: { type: 'Running' } } as never], profiles: [] })
    busy('t1')
    render(<AgentMonitoringPicker />)
    const pick = async () => {
      resetModalCloseForTest()
      act(() => useMonitoringPickerStore.getState().open('v1', 's1'))
      fireEvent.click(document.querySelector('[data-monitoring-candidate="a1"]')!)
      // Else the question is held for its first second, as one that follows another dialog (ADR-0547).
      resetModalCloseForTest()
      await settled()
    }
    await pick()
    fireEvent.keyDown(screen.getByTestId('terminal-close-cancel'), { key: 'Escape' })
    await settled()
    expect(shell.calls).toEqual([])
    await pick()
    await answer('confirm')
    expect(shell.calls).toEqual([['assign_agent', { ...AT, agentId: 'a1', keepTerminal: true, letGo: 't1' }]])
  })

  it('an agent that comes after a wait takes the place of the terminal that stood there when it was asked for, and of no other', async () => {
    const assigned = () => shell.calls.filter(([cmd]) => cmd === 'assign_agent').map(([, args]) => args)
    await runAsHuman('slot.createAgentHere', { viewId: 'v1', slotId: 's2' })
    expect(assigned()).toEqual([{ viewId: 'v1', slotId: 's2', agentId: 'a1', keepTerminal: true, letGo: null }])
    shell.calls = []
    await runAsHuman('slot.createAgentHere', AT)
    await run('slot.createAgentHere', AT)
    expect(assigned()).toEqual(Array(2).fill({ ...AT, agentId: 'a1', keepTerminal: true, letGo: 't1' }))

    shell.calls = []
    useAgentStore.setState({ agents: [{ id: 'a1', cwd: 'C:/x', status: { type: 'Running' } } as never], profiles: [] })
    render(<AgentMonitoringPicker />)
    act(() => useMonitoringPickerStore.getState().open('v1', 's2'))
    fireEvent.click(document.querySelector('[data-monitoring-candidate="a1"]')!)
    await settled()
    expect(assigned()).toEqual([{ viewId: 'v1', slotId: 's2', agentId: 'a1', keepTerminal: true, letGo: null }])
  })

  it('a Library that some slot has already is only shown there, so the shell is told the number and nobody is asked', async () => {
    const look = vi.fn(async (_scope: unknown) => ({ leaving: [], busy: [] }))
    shell.leaving = look
    await runAsHuman('slot.fill.library2', AT)
    expect(look.mock.calls).toEqual([[{ ...SLOT, library: 2 }]])
    expect([dialog(), shell.calls.length]).toEqual([null, 1])
  })

  it('nobody is asked by an agent\'s call, nor about a slot without a terminal, which closes in the same turn', async () => {
    const look = busy('t1')
    await run('slot.close', AT)
    await run('slot.empty', AT)
    await run('tab.close', { window: 'main', view: 'v1' })
    await run('layout.setSlotContent', { ...AT, content: { type: 'agent_list' } })
    let closed = false
    closeAsking(tabCanvas('v2'), () => (closed = true))
    expect(closed).toBe(true)
    await runAsHuman('slot.empty', { viewId: 'v1', slotId: 's2' })
    expect([look.mock.calls.length, shell.calls.length, dialog()]).toEqual([0, 5, null])
  })
})

describe('more than one question, more than one close', () => {
  it('the terminals come before the drafts: kept after all, no draft was thrown away', async () => {
    const dirtyIn = (slot: string) =>
      addBinding({ daemonId: 'd', path: `${slot}.yaml`, dirty: true, element: () => document.querySelector(`[data-slot-id="${slot}"]`) } as never)
    dirtyIn('s2')
    try {
      busy('t1')
      const close = vi.fn()
      const done = closeAsking(tabCanvas('v1'), close)
      await settled()
      expect(screen.queryByTestId('terminal-close-overlay')).not.toBeNull()
      expect(screen.queryByTestId('draft-close-overlay')).toBeNull()
      await answer('confirm')
      expect(screen.queryByTestId('draft-close-overlay')).not.toBeNull()
      expect(screen.queryByTestId('terminal-close-overlay')).toBeNull()
      act(giveUpClose)
      await done
      expect(close).not.toHaveBeenCalled()
      // Emptying a slot never asked about a draft, and does not now.
      await runAsHuman('slot.empty', { viewId: 'v1', slotId: 's2' })
      expect(shell.calls[shell.calls.length - 1][0]).toBe('set_slot_content')
      expect(dialog()).toBeNull()
    } finally {
      resetDraftViewsForTest()
    }
  })

  it('a dialog that came up during the look is not covered by the question: the close does not run, and one with nothing to ask does', async () => {
    const warn = vi.spyOn(console, 'warn').mockImplementation(() => {})
    let say!: (busy: string[]) => void
    shell.leaving = () => new Promise(resolve => (say = ids => resolve({ leaving: ids, busy: ids })))
    const other = () => render(<ConfirmDialog testId="other" title="Another question" confirmLabel="OK" onAnswer={() => {}} />)

    for (const [ids, calls] of [[['t1'], 0], [[], 1]] as const) {
      const done = runAsHuman('slot.close', AT)
      await settled()
      const dialogs = other()
      say([...ids])
      await done
      expect([screen.queryByTestId('terminal-close-overlay'), shell.calls.length]).toEqual([null, calls])
      dialogs.unmount()
    }
    expect(warn).toHaveBeenCalledTimes(1)

    // One that stood there before, as under a pop-out's ✕, holds nothing back.
    const dialogs = other()
    const done = runAsHuman('slot.close', AT)
    await settled()
    say(['t1'])
    await settled()
    expect(screen.queryByTestId('terminal-close-overlay')).not.toBeNull()
    act(giveUpClose)
    await done
    dialogs.unmount()
  })

  it('a second press while the terminals are looked at runs by itself, one under the question does not', async () => {
    const warn = vi.spyOn(console, 'warn').mockImplementation(() => {})
    let say!: (busy: string[]) => void
    shell.leaving = () => new Promise(resolve => (say = ids => resolve({ leaving: ids, busy: ids })))
    const first = runAsHuman('slot.close', AT) as Promise<unknown>
    await settled()
    await runAsHuman('slot.close', { viewId: 'v1', slotId: 's2' })
    expect(shell.calls).toEqual([['close_slot', { viewId: 'v1', slotId: 's2' }]])
    say(['t1'])
    await settled()
    await runAsHuman('slot.close', { viewId: 'v1', slotId: 's2' })
    expect(shell.calls).toHaveLength(1)
    await answer('confirm')
    await first
    expect(shell.calls).toHaveLength(2)
    expect(warn).toHaveBeenCalledTimes(1)
  })
})
