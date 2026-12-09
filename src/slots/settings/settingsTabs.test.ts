// ADR-0462: the settings tab registry — order, re-registration, and which tab a slot shows.

import { afterEach, describe, expect, it, vi } from 'vitest'

import {
  __resetSettingsTabsForTest,
  isOpenable,
  registerSettingsTab,
  settingsTabs,
  shownSettingsTab,
  type OpenableSettingsTab,
} from './settingsTabs'

const Panel = () => null
// Only `pc_connection` is openable today; the tests need a second openable id, so it is cast past the shell's list.
const openable = (id: string, order: number): OpenableSettingsTab =>
  ({ id, title: () => id, order, panel: Panel }) as unknown as OpenableSettingsTab

afterEach(() => {
  __resetSettingsTabsForTest()
  vi.restoreAllMocks()
})

describe('settings tab registry', () => {
  it('lists tabs by order whatever the registration order, ties by id', () => {
    registerSettingsTab({ id: 'later', title: () => 'later', order: 30 })
    registerSettingsTab(openable('b', 10))
    registerSettingsTab(openable('a', 10))
    expect(settingsTabs().map(tab => tab.id)).toEqual(['a', 'b', 'later'])
  })

  it('a re-registered id warns and replaces the earlier entry', () => {
    const warn = vi.spyOn(console, 'warn').mockImplementation(() => {})
    registerSettingsTab({ id: 'x', title: () => 'first', order: 1 })
    registerSettingsTab({ id: 'x', title: () => 'second', order: 1 })
    expect(warn).toHaveBeenCalledOnce()
    expect(settingsTabs().map(tab => tab.title())).toEqual(['second'])
  })

  it('an entry without a panel is coming soon, one with a panel is openable', () => {
    registerSettingsTab({ id: 'soon', title: () => 'soon', order: 1 })
    registerSettingsTab(openable('open', 2))
    expect(settingsTabs().map(isOpenable)).toEqual([false, true])
  })
})

describe('shownSettingsTab', () => {
  it('shows the saved tab when it is a registered openable tab', () => {
    registerSettingsTab(openable('first', 1))
    registerSettingsTab(openable('second', 2))
    expect(shownSettingsTab('second')?.id).toBe('second')
  })

  it('an unknown or coming-soon id shows the first openable tab, skipping coming-soon entries', () => {
    registerSettingsTab({ id: 'soon', title: () => 'soon', order: 1 })
    registerSettingsTab(openable('first', 2))
    registerSettingsTab(openable('second', 3))
    expect(shownSettingsTab('from_the_future')?.id).toBe('first')
    expect(shownSettingsTab('soon')?.id).toBe('first')
  })

  it('no openable tab → null', () => {
    registerSettingsTab({ id: 'soon', title: () => 'soon', order: 1 })
    expect(shownSettingsTab('soon')).toBeNull()
  })
})
