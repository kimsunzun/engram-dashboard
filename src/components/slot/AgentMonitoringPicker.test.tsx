// ADR-0531: the agent monitoring picker renders through the shared `Modal` — its own keys, the keymap paused, no overlay marker — and
//   returns focus to the element focused when it opened after Esc or a press outside its box (backdrop, title row); after a selection it asks for the focus in the filled slot.

import { act, cleanup, fireEvent, render, screen } from '@testing-library/react'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'

const assignAgent = vi.hoisted(() => vi.fn(async () => undefined))
// Assignment goes no further than this stub — no shell invoke.
vi.mock('../../store/viewStore', () => ({
  useViewStore: { getState: () => ({ assignAgent, layouts: {}, slotGenerations: { s1: 7 } }) },
  // Read by the keymap's focused-slot fallback (`commands/keybindings.ts`) — no tab here.
  currentViewId: () => null,
}))

import AgentMonitoringPicker from './AgentMonitoringPicker'
import SlotContextMenu from './SlotContextMenu'
import { useMonitoringPickerStore } from '../../store/monitoringPickerStore'
import { useAgentStore } from '../../store/agentStore'
import { useSlotFocusRequest } from '../../store/slotFocusRequestStore'
import type { AgentInfo } from '../../api/types'
import type { KeybindingsClient } from '../../api/keybindingsClient'
import { installKeybindings } from '../../commands/keybindings'
import { __resetRegistryForTest, register } from '../../commands/registry'
import { __resetDefaultKeybindingsForTest, registerDefaultKeybindings } from '../../keymap/rows'
import { t } from '../../i18n'
import { Modal, MODAL_GUARD_MS } from '../ui/Modal'
import { MODAL_LIVE } from '../ui/modalStack'
import { register as registerPanel } from '../../slots/settings/leaveCheck'
import LeavePrompt from '../../slots/settings/LeavePrompt'
import { SLOT_FRAME_SELECTOR } from '../../keymap/areas'
import { __resetKeyFailuresForTest, keyFailures } from '../../keymap/keyFailures'

// jsdom has no ResizeObserver, which the ScrollArea of a box whose bar stays in view asks for at its first drawing.
globalThis.ResizeObserver ||= class {
  observe() {}
  unobserve() {}
  disconnect() {}
} as unknown as typeof ResizeObserver

const running = (id: string, cwd: string) =>
  ({ id, name: '', cwd, status: { type: 'Running' }, cols: 80, rows: 24, epoch: 1 }) as unknown as AgentInfo

/** As `WindowLayout.tsx` mounts it — a fresh picker for every open (`key={openId}`). */
function Host() {
  const openId = useMonitoringPickerStore(s => s.openId)
  return <AgentMonitoringPicker key={openId} />
}

const overlay = () => screen.queryByTestId('agent-monitoring-picker')
const search = () => document.querySelector('[data-monitoring-picker-search="1"]') as HTMLInputElement
const open = () => act(() => useMonitoringPickerStore.getState().open('v1', 's1'))

beforeEach(() => {
  __resetKeyFailuresForTest()
  assignAgent.mockClear()
  useAgentStore.setState({ agents: [], profiles: [] })
  useMonitoringPickerStore.setState({ target: null, opener: null })
  useSlotFocusRequest.setState({ request: null })
})
afterEach(() => {
  cleanup()
  useMonitoringPickerStore.setState({ target: null, opener: null })
  document.body.replaceChildren()
})

describe('AgentMonitoringPicker — through the shared Modal (ADR-0531)', () => {
  it('opens as a modal dialog named by its label, with focus in the search field and no overlay marker', () => {
    render(<Host />)
    expect(overlay()).toBeNull()
    open()
    const dialog = screen.getByRole('dialog')
    expect(dialog.getAttribute('aria-modal')).toBe('true')
    expect(document.getElementById(dialog.getAttribute('aria-labelledby')!)?.textContent).toBe(t('agent.monitoringLabel'))
    expect(document.activeElement).toBe(search())
    expect(document.querySelector('[data-engram-overlay]')).toBeNull()
  })

  it('Esc in the search field closes it', () => {
    render(<Host />)
    open()
    fireEvent.keyDown(search(), { key: 'Escape' })
    expect(useMonitoringPickerStore.getState().target).toBeNull()
    expect(overlay()).toBeNull()
  })

  it('a press on the backdrop closes it; a press inside the box does not', () => {
    render(<Host />)
    open()
    fireEvent.mouseDown(search())
    expect(overlay()).not.toBeNull()
    fireEvent.mouseDown(overlay()!)
    expect(useMonitoringPickerStore.getState().target).toBeNull()
    expect(overlay()).toBeNull()
  })

  it('arrows (Alt+Down included) and Enter pick a candidate as before', async () => {
    useAgentStore.setState({ agents: [running('a1', 'C:/one'), running('a2', 'C:/two'), running('a3', 'C:/three')] })
    render(<Host />)
    open()
    const looksSelected = () =>
      [...document.querySelectorAll<HTMLElement>('[data-monitoring-candidate]')].map(row => [row.classList.contains('row-selected'), row.style.background])
    expect(looksSelected()[0]).toEqual([true, ''])
    fireEvent.keyDown(search(), { key: 'ArrowDown' })
    expect(looksSelected().slice(0, 2)).toEqual([
      [false, ''],
      [true, ''],
    ])
    fireEvent.keyDown(search(), { key: 'ArrowDown', altKey: true })
    fireEvent.keyDown(search(), { key: 'ArrowUp' })
    fireEvent.keyDown(search(), { key: 'Enter' })
    expect(useMonitoringPickerStore.getState().target).toBeNull()
    // ADR-0512: the choice goes through the leave seam first (async).
    await vi.waitFor(() => expect(assignAgent).toHaveBeenCalledWith('v1', 's1', 'a2', null))
  })

  // ADR-0602. jsdom has no layout: the classes are what keeps the text off the bar (measured in the browser once).
  it('a row is no wider than the list, its long texts are cut and end before the bar that stays in view', () => {
    useAgentStore.setState({ agents: [running('a1', 'C:/one')] })
    render(<Host />)
    open()
    const row = document.querySelector('[data-monitoring-candidate="a1"]')!
    expect(row.parentElement!.className.split(' ')).toContain('contain-inline-size')
    // 10 px, the width of the bar (`scrollBars.test.ts`).
    expect(row.className.split(' ')).toContain('px-2.5')
    const [name, path] = [...row.children].map(child => child.className.split(' '))
    expect(name).toEqual(expect.arrayContaining(['max-w-[60%]', 'truncate']))
    expect(path).toEqual(expect.arrayContaining(['min-w-0', 'truncate']))
  })

  // T-330. That the list scrolls at all needs layout, which jsdom has not: measured in a browser.
  it('the arrow keys and a new search bring the selected row into view; a still pointer the list moves under selects nothing, one that moves does', () => {
    const shown: (string | undefined)[] = []
    const native = Element.prototype.scrollIntoView
    Element.prototype.scrollIntoView = function (this: HTMLElement, options) {
      expect(options).toEqual({ block: 'nearest' })
      shown.push(this.dataset.monitoringCandidate)
    }
    try {
      useAgentStore.setState({ agents: [running('a1', 'C:/one'), running('a2', 'C:/two'), running('a3', 'C:/three')] })
      render(<Host />)
      open()
      const row = (id: string) => document.querySelector<HTMLElement>(`[data-monitoring-candidate="${id}"]`)!
      const selected = () => document.querySelector<HTMLElement>('[data-monitoring-candidate].row-selected')?.dataset.monitoringCandidate
      shown.length = 0
      fireEvent.keyDown(search(), { key: 'ArrowDown' })
      fireEvent.keyDown(search(), { key: 'ArrowDown' })
      fireEvent.keyDown(search(), { key: 'ArrowUp' })
      expect(shown).toEqual(['a2', 'a3', 'a2'])
      // What a browser sends when the list scrolls under a pointer that does not move.
      fireEvent.mouseEnter(row('a1'))
      expect(selected()).toBe('a2')
      fireEvent.mouseMove(row('a3'))
      expect(selected()).toBe('a3')
      expect(shown).toHaveLength(3)
      fireEvent.change(search(), { target: { value: 'C:/t' } })
      expect(selected()).toBe('a2')
      expect(shown).toEqual(['a2', 'a3', 'a2', 'a2'])
    } finally {
      Element.prototype.scrollIntoView = native
    }
  })

  it('a refused assignment shows a failure band; the popup is closed all the same', async () => {
    const warn = vi.spyOn(console, 'warn').mockImplementation(() => {})
    assignAgent.mockRejectedValueOnce(new Error('refused (test)'))
    useAgentStore.setState({ agents: [running('a1', 'C:/one')] })
    render(<Host />)
    open()
    fireEvent.keyDown(search(), { key: 'Enter' })
    expect(overlay()).toBeNull()
    await vi.waitFor(() =>
      expect(keyFailures()).toEqual([expect.objectContaining({ key: null, commandId: 'slot.assignRunningAgent', message: 'refused (test)' })]),
    )
    warn.mockRestore()
  })

  it('a modal stacked over it and closed again gives the focus back to the search field, and Esc still closes the picker', () => {
    render(<Host />)
    open()
    const stacked = render(
      <Modal onBack="must-answer" testId="stacked" labelledBy="stacked-title">
        <p id="stacked-title">stacked</p>
        <button>ok</button>
      </Modal>,
    )
    expect(document.activeElement).not.toBe(search())
    stacked.unmount()
    expect(document.activeElement).toBe(search())
    fireEvent.keyDown(search(), { key: 'Escape' })
    expect(useMonitoringPickerStore.getState().target).toBeNull()
  })
})

// ADR-0484: `Modal` holds the keymap pause while the picker is open, so a shortcut does not change the screen beneath it.
describe('AgentMonitoringPicker — keymap paused while open', () => {
  const noRows: KeybindingsClient = {
    snapshot: () => null,
    subscribe: () => () => {},
    write: () => Promise.reject(new Error('unused')),
    pull: () => Promise.reject(new Error('unused')),
    install: () => () => {},
  }
  let dispose: (() => void) | null = null
  const tabNext = vi.fn()

  beforeEach(() => {
    __resetRegistryForTest()
    __resetDefaultKeybindingsForTest()
    tabNext.mockReset()
    register({ id: 'tab.next', title: () => 'next', run: tabNext })
    registerDefaultKeybindings([{ key: 'ctrl+tab', area: 'global', command: 'tab.next' }])
    dispose = installKeybindings(noRows)
  })
  afterEach(() => {
    dispose?.()
    dispose = null
  })

  const ctrlTab = (target: EventTarget) => {
    const e = new KeyboardEvent('keydown', { key: 'Tab', code: 'Tab', ctrlKey: true, bubbles: true, cancelable: true })
    target.dispatchEvent(e)
    return e
  }

  it('with the picker open Ctrl+Tab does nothing, its own Esc still closes it, and afterwards Ctrl+Tab runs again', () => {
    render(<Host />)
    open()
    expect(document.activeElement).toBe(search())
    ctrlTab(search())
    expect(tabNext).not.toHaveBeenCalled()
    // The Modal's Tab trap takes Ctrl+Tab as a Tab (key `Tab`) and keeps the focus inside.
    expect(document.activeElement).toBe(search())
    fireEvent.keyDown(search(), { key: 'Escape' })
    expect(useMonitoringPickerStore.getState().target).toBeNull()
    ctrlTab(document.body)
    expect(tabNext).toHaveBeenCalledTimes(1)
  })

  it('unmounting while open releases the hold', () => {
    const view = render(<Host />)
    open()
    view.unmount()
    ctrlTab(document.body)
    expect(tabNext).toHaveBeenCalledTimes(1)
  })
})

// ADR-0531 decision 4 · ADR-0577: focus goes back after Esc or a press outside the box (backdrop, title row) — to the element focused when the
//   picker opened, else into the target slot's frame. After a selection the picker moves none and asks for it (`ShownTabFocus.test.tsx` has where it goes).
describe('AgentMonitoringPicker — focus return', () => {
  /** Tab `v1` with slot `s1`: a frame holding a rich-slot-like root (`tabIndex` -1) and the opener button. */
  function slotFixture({ richRoot = true }: { richRoot?: boolean } = {}) {
    const view = document.createElement('div')
    view.setAttribute('data-view-id', 'v1')
    const frame = document.createElement('div')
    frame.className = 'engram-slot-frame'
    frame.setAttribute('data-slot-id', 's1')
    const root = document.createElement('div')
    root.tabIndex = -1
    if (richRoot) frame.appendChild(root)
    const opener = document.createElement('button')
    opener.textContent = 'opener'
    frame.appendChild(opener)
    view.appendChild(frame)
    document.body.appendChild(view)
    expect(frame.matches(SLOT_FRAME_SELECTOR)).toBe(true)
    return { view, frame, root, opener }
  }

  it('Esc returns focus to the element focused when it opened', () => {
    const { opener } = slotFixture()
    render(<Host />)
    act(() => opener.focus())
    open()
    expect(document.activeElement).toBe(search())
    fireEvent.keyDown(search(), { key: 'Escape' })
    expect(document.activeElement).toBe(opener)
  })

  it('a backdrop press returns focus the same way', () => {
    const { opener } = slotFixture()
    render(<Host />)
    act(() => opener.focus())
    open()
    fireEvent.mouseDown(overlay()!)
    expect(document.activeElement).toBe(opener)
  })

  // ADR-0540: the title row is not under the overlay, so the press lands on it.
  it('a press on the title row closes it and returns focus the same way; a right press does not close it', () => {
    const { opener } = slotFixture()
    render(<div data-testid="row" data-tauri-drag-region="" {...MODAL_LIVE} />)
    render(<Host />)
    act(() => opener.focus())
    open()
    expect(fireEvent.mouseDown(screen.getByTestId('row'), { button: 2 })).toBe(false)
    expect(overlay()).not.toBeNull()
    expect(fireEvent.mouseDown(screen.getByTestId('row'), { button: 0 })).toBe(false)
    expect(overlay()).toBeNull()
    expect(document.activeElement).toBe(opener)
  })

  it('closing beneath another modal does not give the focus to a title-row button that had it (ADR-0540)', () => {
    render(<button type="button" data-testid="caption" {...MODAL_LIVE} />)
    render(<Host />)
    act(() => screen.getByTestId('caption').focus())
    open()
    render(
      <Modal onBack="must-answer" testId="above" labelledBy="above-title">
        <p id="above-title">above</p>
      </Modal>,
    )
    const above = document.activeElement
    expect(screen.getByTestId('above').contains(above)).toBe(true)
    fireEvent.keyDown(search(), { key: 'Escape' })
    expect(overlay()).toBeNull()
    expect(document.activeElement).toBe(above)
  })

  it('opened from the slot menu: Esc returns focus to the element focused before the menu opened', () => {
    __resetRegistryForTest()
    // Stand-in for `slotContentCommands.ts`'s command: it only opens the picker at the menu's coordinates.
    register({
      id: 'slot.assignRunningAgent',
      title: () => 'monitor',
      run: args => useMonitoringPickerStore.getState().open(String(args?.viewId), String(args?.slotId)),
    })
    const { frame, opener } = slotFixture()
    const menuHost = document.createElement('div')
    frame.appendChild(menuHost)
    render(<Host />)
    act(() => opener.focus())
    const menu = render(
      <SlotContextMenu
        x={0}
        y={0}
        items={[{ id: 'slot.assignRunningAgent', title: 'Monitor', run: vi.fn(), group: 'content', separatorBefore: false }]}
        ctx={{ viewId: 'v1', slotId: 's1', agentId: null }}
        onClose={() => menu.unmount()}
      />,
      { container: menuHost },
    )
    expect(document.activeElement).toBe(menuHost.firstElementChild)
    fireEvent.click(screen.getByText('Monitor'))
    expect(document.activeElement).toBe(search())
    fireEvent.keyDown(search(), { key: 'Escape' })
    expect(document.activeElement).toBe(opener)
  })

  it('a second open while it is open keeps the first opener — Esc goes there, not to the replaced search field', () => {
    const { opener } = slotFixture()
    vi.useFakeTimers()
    render(<Host />)
    act(() => opener.focus())
    open()
    const first = search()
    open()
    expect(search()).not.toBe(first)
    expect(document.activeElement).toBe(search())
    // It took the place of a modal: its first second is held (ADR-0547).
    act(() => void vi.advanceTimersByTime(MODAL_GUARD_MS))
    fireEvent.keyDown(search(), { key: 'Escape' })
    expect(document.activeElement).toBe(opener)
    vi.useRealTimers()
  })

  it('the opener is gone → the tabIndex -1 element of the target slot\'s frame', () => {
    const { opener, root } = slotFixture()
    render(<Host />)
    act(() => opener.focus())
    open()
    opener.remove()
    fireEvent.keyDown(search(), { key: 'Escape' })
    expect(document.activeElement).toBe(root)
  })

  it('the opener refuses the focus (disabled) → the frame fallback', () => {
    const { opener, root } = slotFixture()
    render(<Host />)
    act(() => opener.focus())
    open()
    opener.disabled = true
    fireEvent.keyDown(search(), { key: 'Escape' })
    expect(document.activeElement).toBe(root)
  })

  it('the opener sits under an [inert] ancestor → the frame fallback', () => {
    const { opener, root } = slotFixture()
    const wrap = document.createElement('div')
    opener.replaceWith(wrap)
    wrap.appendChild(opener)
    render(<Host />)
    act(() => opener.focus())
    open()
    wrap.setAttribute('inert', '')
    fireEvent.keyDown(search(), { key: 'Escape' })
    expect(document.activeElement).toBe(root)
  })

  it('the frame fallback lands in the target tab\'s frame, not in another tab\'s frame with the same slot id', () => {
    const other = document.createElement('div')
    other.setAttribute('data-view-id', 'v2')
    const otherFrame = document.createElement('div')
    otherFrame.className = 'engram-slot-frame'
    otherFrame.setAttribute('data-slot-id', 's1')
    const otherRoot = document.createElement('div')
    otherRoot.tabIndex = -1
    otherFrame.appendChild(otherRoot)
    other.appendChild(otherFrame)
    document.body.appendChild(other)
    expect(otherFrame.matches(SLOT_FRAME_SELECTOR)).toBe(true)
    const { opener, root } = slotFixture()
    render(<Host />)
    act(() => opener.focus())
    open()
    opener.remove()
    fireEvent.keyDown(search(), { key: 'Escape' })
    expect(document.activeElement).toBe(root)
  })

  it('the opener is gone and the frame has no tabIndex -1 element → focus stays on the body', () => {
    const { opener } = slotFixture({ richRoot: false })
    render(<Host />)
    act(() => opener.focus())
    open()
    opener.remove()
    fireEvent.keyDown(search(), { key: 'Escape' })
    expect(document.activeElement).toBe(document.body)
  })

  it('after a selection it moves no focus itself — it asks for it in the filled slot', async () => {
    useAgentStore.setState({ agents: [running('a1', 'C:/one')] })
    const { opener } = slotFixture()
    render(<Host />)
    act(() => opener.focus())
    open()
    fireEvent.click(document.querySelector('[data-monitoring-candidate="a1"]')!)
    await act(async () => {})
    expect(assignAgent).toHaveBeenCalledWith('v1', 's1', 'a1', null)
    expect(useMonitoringPickerStore.getState().target).toBeNull()
    expect(document.activeElement).toBe(document.body)
    expect(useSlotFocusRequest.getState().request).toEqual({ viewId: 'v1', slotId: 's1', agentId: 'a1', generation: 7 })
  })

  // T-283 · ADR-0512: the question belongs at the choice, not where the picker opens.
  it('a choice over a panel with unsaved changes asks first: Cancel assigns nothing and gives the focus back to the opener, Leave assigns', async () => {
    useAgentStore.setState({ agents: [running('a1', 'C:/one')] })
    const unregister = registerPanel('s1', {
      commit: () => {},
      hasPendingEdits: () => true,
      inFlight: () => [],
    })
    vi.useFakeTimers()
    try {
      const { opener } = slotFixture()
      render(<Host />)
      render(<LeavePrompt label="main" />)
      act(() => opener.focus())
      open()
      expect(screen.queryByTestId('leave-prompt-overlay')).toBeNull()
      await act(async () => void fireEvent.keyDown(search(), { key: 'Enter' }))
      expect(overlay()).toBeNull()
      // The prompt follows the picker, so its first second is held (ADR-0547).
      await act(async () => void vi.advanceTimersByTime(MODAL_GUARD_MS))
      await act(async () => void fireEvent.click(screen.getByTestId('leave-prompt-cancel')))
      expect(screen.queryByTestId('leave-prompt-overlay')).toBeNull()
      expect(assignAgent).not.toHaveBeenCalled()
      expect(useSlotFocusRequest.getState().request).toBeNull()
      expect(document.activeElement).toBe(opener)

      open()
      // The picker follows the prompt now, so its first second is held too.
      await act(async () => void vi.advanceTimersByTime(MODAL_GUARD_MS))
      await act(async () => void fireEvent.keyDown(search(), { key: 'Enter' }))
      await act(async () => void vi.advanceTimersByTime(MODAL_GUARD_MS))
      expect(useSlotFocusRequest.getState().request).toBeNull()
      await act(async () => void fireEvent.click(screen.getByTestId('leave-prompt-leave')))
      expect(assignAgent).toHaveBeenCalledWith('v1', 's1', 'a1', null)
      expect(useSlotFocusRequest.getState().request).toMatchObject({ slotId: 's1', agentId: 'a1' })
    } finally {
      unregister()
      vi.useRealTimers()
    }
  })
})
