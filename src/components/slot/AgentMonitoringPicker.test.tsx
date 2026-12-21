// ADR-0237: the agent monitoring popup's backdrop carries an overlay marker only while open — that Esc is the key that closes the popup, so
//   the chat area behind it must not interrupt the turn.

import { act, cleanup, fireEvent, render } from '@testing-library/react'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'

// Assignment (on-select) is not this test's concern — blocked so no shell invoke gets in.
vi.mock('../../store/viewStore', () => ({
  useViewStore: { getState: () => ({ assignAgent: vi.fn(async () => undefined), layouts: {} }) },
  // Read by the keymap's focused-slot fallback (`commands/keybindings.ts`) — no tab here.
  currentViewId: () => null,
}))

import AgentMonitoringPicker from './AgentMonitoringPicker'
import { OVERLAY_SELECTOR } from './interruptKey'
import { useMonitoringPickerStore } from '../../store/monitoringPickerStore'
import { useAgentStore } from '../../store/agentStore'
import type { KeybindingsClient } from '../../api/keybindingsClient'
import { installKeybindings } from '../../commands/keybindings'
import { __resetRegistryForTest, register } from '../../commands/registry'
import { __resetDefaultKeybindingsForTest, registerDefaultKeybindings } from '../../keymap/rows'

const backdrop = (): Element | null => document.querySelector('[data-monitoring-picker-backdrop="1"]')

beforeEach(() => {
  useAgentStore.setState({ agents: [], profiles: [] })
  useMonitoringPickerStore.setState({ target: null })
})
afterEach(() => {
  cleanup()
  useMonitoringPickerStore.setState({ target: null })
})

describe('AgentMonitoringPicker — overlay marker (ADR-0237)', () => {
  it('when closed there is no marker, and when opened the backdrop carries the marker', () => {
    render(<AgentMonitoringPicker />)
    expect(document.querySelector(OVERLAY_SELECTOR)).toBeNull()
    act(() => useMonitoringPickerStore.getState().open('v1', 's1'))
    expect(backdrop()).not.toBeNull()
    expect(document.querySelector(OVERLAY_SELECTOR)).toBe(backdrop())
  })

  it('when closed by document Esc the marker also disappears', () => {
    render(<AgentMonitoringPicker />)
    act(() => useMonitoringPickerStore.getState().open('v1', 's1'))
    fireEvent.keyDown(document, { key: 'Escape' })
    expect(useMonitoringPickerStore.getState().target).toBeNull()
    expect(document.querySelector(OVERLAY_SELECTOR)).toBeNull()
  })

  it('when closed by pressing the backdrop the marker also disappears', () => {
    render(<AgentMonitoringPicker />)
    act(() => useMonitoringPickerStore.getState().open('v1', 's1'))
    fireEvent.click(backdrop()!)
    expect(document.querySelector(OVERLAY_SELECTOR)).toBeNull()
  })
})

// ADR-0484: until the picker renders through `Modal`, it holds the keymap pause itself while open, so a shortcut does not change the
//   screen beneath its backdrop.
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
    render(<AgentMonitoringPicker />)
    act(() => useMonitoringPickerStore.getState().open('v1', 's1'))
    const input = document.querySelector('[data-monitoring-picker="1"] input') as HTMLInputElement
    expect(document.activeElement).toBe(input)
    const blocked = ctrlTab(input)
    expect(tabNext).not.toHaveBeenCalled()
    expect(blocked.defaultPrevented).toBe(false)
    fireEvent.keyDown(input, { key: 'Escape' })
    expect(useMonitoringPickerStore.getState().target).toBeNull()
    ctrlTab(document.body)
    expect(tabNext).toHaveBeenCalledTimes(1)
  })

  it('unmounting while open releases the hold', () => {
    const view = render(<AgentMonitoringPicker />)
    act(() => useMonitoringPickerStore.getState().open('v1', 's1'))
    view.unmount()
    ctrlTab(document.body)
    expect(tabNext).toHaveBeenCalledTimes(1)
  })
})
