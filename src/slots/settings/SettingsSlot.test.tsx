// ADR-0462: the settings slot — the registered tabs (the production registrations first), the shown tab, and what choosing writes.

import { cleanup, fireEvent, render, screen } from '@testing-library/react'
import { afterEach, describe, expect, it, vi } from 'vitest'

const fireAndForget = vi.hoisted(() => vi.fn())
vi.mock('../../commands/dispatch', () => ({ fireAndForget }))

import SettingsSlot from './SettingsSlot'
import { __resetSettingsTabsForTest, registerSettingsTab, type OpenableSettingsTab } from './settingsTabs'

afterEach(() => {
  cleanup()
  fireAndForget.mockReset()
})

const tabIds = () => screen.getAllByRole('tab').map(tab => tab.getAttribute('data-settings-tab'))
const tabOf = (id: string) => screen.getAllByRole('tab').find(tab => tab.getAttribute('data-settings-tab') === id)!

describe('SettingsSlot — the production tabs', () => {
  it('lists PC connection, then the two coming-soon entries, with their names', () => {
    render(<SettingsSlot viewId="v1" slotId="s1" tab="pc_connection" />)
    expect(tabIds()).toEqual(['pc_connection', 'shortcuts', 'context_menu'])
    expect(screen.getAllByRole('tab').map(tab => tab.textContent)).toEqual([
      'PC connection',
      'ShortcutsComing soon',
      'Right-click menuComing soon',
    ])
  })

  it('the saved openable tab is selected and its panel shown', () => {
    render(<SettingsSlot viewId="v1" slotId="s1" tab="pc_connection" />)
    expect(tabOf('pc_connection').getAttribute('aria-selected')).toBe('true')
    expect(screen.getByTestId('settings-pc-connection')).toBeTruthy()
  })

  it('a coming-soon entry is disabled, never selected, and a click writes nothing', () => {
    render(<SettingsSlot viewId="v1" slotId="s1" tab="pc_connection" />)
    for (const id of ['shortcuts', 'context_menu']) {
      const entry = tabOf(id) as HTMLButtonElement
      expect(entry.disabled).toBe(true)
      expect(entry.getAttribute('aria-selected')).toBe('false')
      fireEvent.click(entry)
    }
    expect(screen.getAllByTestId('settings-coming-soon')).toHaveLength(2)
    expect(fireAndForget).not.toHaveBeenCalled()
  })

  it('a saved tab this version does not know shows the first openable tab without writing it back', () => {
    render(<SettingsSlot viewId="v1" slotId="s1" tab="from_the_future" />)
    expect(tabOf('pc_connection').getAttribute('aria-selected')).toBe('true')
    expect(screen.getByTestId('settings-pc-connection')).toBeTruthy()
    expect(fireAndForget).not.toHaveBeenCalled()
  })

  it('the panel is named by the shown tab, which controls it', () => {
    render(<SettingsSlot viewId="v1" slotId="s1" tab="pc_connection" />)
    const panel = screen.getByRole('tabpanel', { name: 'PC connection' })
    expect(tabOf('pc_connection').getAttribute('aria-controls')).toBe(panel.id)
    for (const id of ['shortcuts', 'context_menu']) expect(tabOf(id).hasAttribute('aria-controls')).toBe(false)
  })

  it('two settings slots do not share tab or panel ids', () => {
    render(
      <>
        <SettingsSlot viewId="v1" slotId="s1" tab="pc_connection" />
        <SettingsSlot viewId="v1" slotId="s2" tab="pc_connection" />
      </>,
    )
    const ids = [...screen.getAllByRole('tab'), ...screen.getAllByRole('tabpanel')].map(node => node.id)
    expect(ids.every(id => id !== '')).toBe(true)
    expect(new Set(ids).size).toBe(ids.length)
  })

  it('choosing the tab already shown writes nothing', () => {
    render(<SettingsSlot viewId="v1" slotId="s1" tab="pc_connection" />)
    fireEvent.click(tabOf('pc_connection'))
    expect(fireAndForget).not.toHaveBeenCalled()
  })
})

// Runs last: it empties the registry the production describe above relies on.
describe('SettingsSlot — choosing a tab', () => {
  const second = (() => <p data-testid="second-panel" />) as OpenableSettingsTab['panel']
  const register = () => {
    __resetSettingsTabsForTest()
    registerSettingsTab({ id: 'pc_connection', title: () => 'first', order: 1, panel: () => <p data-testid="first-panel" /> })
    // A second openable id is cast past the shell's list (only `pc_connection` is openable today).
    registerSettingsTab({ id: 'second', title: () => 'second', order: 2, panel: second } as unknown as OpenableSettingsTab)
  }

  it('writes the chosen tab into this slot through layout.setSlotContent', () => {
    register()
    render(<SettingsSlot viewId="v1" slotId="s1" tab="pc_connection" />)
    expect(screen.getByTestId('first-panel')).toBeTruthy()
    fireEvent.click(tabOf('second'))
    expect(fireAndForget).toHaveBeenCalledWith('layout.setSlotContent', {
      viewId: 'v1',
      slotId: 's1',
      content: { type: 'settings', tab: 'second' },
    })
  })

  it('shows the tab the slot holds once the shell has written it', () => {
    register()
    render(<SettingsSlot viewId="v1" slotId="s1" tab="second" />)
    expect(screen.getByTestId('second-panel')).toBeTruthy()
    expect(tabOf('second').getAttribute('aria-selected')).toBe('true')
    expect(screen.getByRole('tabpanel', { name: 'second' }).id).toBe(tabOf('second').getAttribute('aria-controls'))
  })

  it('without a known tab id of its window (viewId null) a choice writes nothing', () => {
    register()
    render(<SettingsSlot viewId={null} slotId="s1" tab="pc_connection" />)
    fireEvent.click(tabOf('second'))
    expect(fireAndForget).not.toHaveBeenCalled()
  })
})
