// ADR-0462: the settings slot — the registered tabs (the production registrations first), the shown tab, and what choosing writes.

import { cleanup, fireEvent, render, screen } from '@testing-library/react'
import { afterEach, describe, expect, it, vi } from 'vitest'

const fireAndForget = vi.hoisted(() => vi.fn())
vi.mock('../../commands/dispatch', () => ({ fireAndForget }))

import { registrationOf } from './leaveCheck'
import SettingsSlot from './SettingsSlot'
import { __resetSettingsTabsForTest, isOpenable, registerSettingsTab, settingsTabs, type OpenableSettingsTab } from './settingsTabs'

// Reads the theme.css source with Node fs — the reason and declaration shape are the same as `store/chatStyleStore.test.ts`.
declare function require(id: string): { readFileSync(p: string, enc: string): string }
declare const process: { cwd(): string }

afterEach(() => {
  cleanup()
  fireAndForget.mockReset()
})

const tabIds = () => screen.getAllByRole('tab').map(tab => tab.getAttribute('data-settings-tab'))
const tabOf = (id: string) => screen.getAllByRole('tab').find(tab => tab.getAttribute('data-settings-tab') === id)!

describe('SettingsSlot — the production tabs', () => {
  it('lists General, PC connection, Agents, then the two coming-soon entries, with their names', () => {
    render(<SettingsSlot viewId="v1" slotId="s1" tab="pc_connection" />)
    expect(tabIds()).toEqual(['general', 'pc_connection', 'agents', 'shortcuts', 'context_menu'])
    expect(screen.getAllByRole('tab').map(tab => tab.textContent)).toEqual([
      'General',
      'PC connection',
      'Agents',
      'ShortcutsComing soon',
      'Right-click menuComing soon',
    ])
  })

  it('the saved openable tab is selected and its panel shown', () => {
    render(<SettingsSlot viewId="v1" slotId="s1" tab="pc_connection" />)
    expect(tabOf('pc_connection').getAttribute('aria-selected')).toBe('true')
    expect(screen.getByTestId('settings-pc-connection')).toBeTruthy()
  })

  // ADR-0548 decision 4: a leave reads the registration of the slot, so a panel without one loses what it is sending.
  it('every tab with a panel is registered with the leave seam while it is shown, each with a registration of its own', () => {
    const at = (tab: string) => <SettingsSlot viewId="v1" slotId="s1" tab={tab} />
    const openable = settingsTabs().filter(isOpenable).map(tab => tab.id)
    expect(openable).toEqual(['general', 'pc_connection', 'agents'])
    const { rerender } = render(at(openable[0]))
    const seen = openable.map(tab => {
      rerender(at(tab))
      return registrationOf('s1')
    })
    expect(seen.every(reg => reg !== undefined)).toBe(true)
    expect(new Set(seen).size).toBe(openable.length)
    cleanup()
    expect(registrationOf('s1')).toBeUndefined()
  })

  // An inline background or colour would beat the look's stylesheet rule (rowStates.css).
  it('only the selected tab takes the shared selected look, with no inline fill or colour over it', () => {
    render(<SettingsSlot viewId="v1" slotId="s1" tab="agents" />)
    const selected = screen.getAllByRole('tab').filter(tab => tab.classList.contains('row-selected'))
    expect(selected).toEqual([tabOf('agents')])
    expect([selected[0].style.background, selected[0].style.color]).toEqual(['', ''])
  })

  // ADR-0462: the S25 tab is openable — its saved id shows its panel, and choosing it writes `agents`.
  it('the Agents tab is openable: its saved id shows its panel, and choosing it writes agents', () => {
    render(<SettingsSlot viewId="v1" slotId="s1" tab="agents" />)
    expect(tabOf('agents').getAttribute('aria-selected')).toBe('true')
    expect(screen.getByTestId('settings-agents')).toBeTruthy()
    cleanup()
    render(<SettingsSlot viewId="v1" slotId="s1" tab="pc_connection" />)
    fireEvent.click(tabOf('agents'))
    expect(fireAndForget).toHaveBeenCalledWith('layout.setSlotContent', {
      viewId: 'v1',
      slotId: 's1',
      content: { type: 'settings', tab: 'agents' },
    })
  })

  // ADR-0548
  it('the General tab is openable: its saved id shows its panel, and choosing it writes general', () => {
    render(<SettingsSlot viewId="v1" slotId="s1" tab="general" />)
    expect(screen.getByTestId('settings-general')).toBeTruthy()
    cleanup()
    render(<SettingsSlot viewId="v1" slotId="s1" tab="pc_connection" />)
    fireEvent.click(tabOf('general'))
    expect(fireAndForget).toHaveBeenCalledWith('layout.setSlotContent', { viewId: 'v1', slotId: 's1', content: { type: 'settings', tab: 'general' } })
  })

  it('a coming-soon entry is disabled, never selected, and a click writes nothing', () => {
    render(<SettingsSlot viewId="v1" slotId="s1" tab="pc_connection" />)
    for (const id of ['shortcuts', 'context_menu']) {
      const entry = tabOf(id) as HTMLButtonElement
      expect(entry.disabled).toBe(true)
      expect(entry.getAttribute('aria-selected')).toBe('false')
      fireEvent.click(entry)
    }
    expect(screen.getAllByText('Coming soon')).toHaveLength(2)
    expect(fireAndForget).not.toHaveBeenCalled()
  })

  it('a saved tab this version does not know shows the first openable tab without writing it back', () => {
    render(<SettingsSlot viewId="v1" slotId="s1" tab="from_the_future" />)
    expect(tabOf('general').getAttribute('aria-selected')).toBe('true')
    expect(screen.getByTestId('settings-general')).toBeTruthy()
    expect(fireAndForget).not.toHaveBeenCalled()
  })

  it('the panel is named by the shown tab, which controls it', () => {
    render(<SettingsSlot viewId="v1" slotId="s1" tab="pc_connection" />)
    const panel = screen.getByRole('tabpanel', { name: 'PC connection' })
    expect(tabOf('pc_connection').getAttribute('aria-controls')).toBe(panel.id)
    for (const id of ['shortcuts', 'context_menu']) expect(tabOf(id).hasAttribute('aria-controls')).toBe(false)
  })

  // T-384. jsdom has no layout and does not know the property; that the room is kept is the browser's.
  it('the panel keeps the room of its scroll bar, so its lines do not wrap anew when the bar comes or goes', () => {
    render(<SettingsSlot viewId="v1" slotId="s1" tab="pc_connection" />)
    expect(screen.getByTestId('settings-panel').style).toMatchObject({ overflow: 'auto', scrollbarGutter: 'stable' })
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

  it('the slot takes its color-scheme from the theme token, so its native scrollbars follow the theme', () => {
    render(<SettingsSlot viewId="v1" slotId="s1" tab="pc_connection" />)
    expect(screen.getByTestId('settings-slot').style.getPropertyValue('color-scheme')).toBe('var(--color-scheme)')
  })

  it.each([
    ['dark', 'dark'],
    ['light', 'light'],
    ['e-ink', 'light'],
  ])('the %s theme sets --color-scheme: %s', (theme, scheme) => {
    const css = require('node:fs').readFileSync(`${process.cwd()}/src/styles/theme.css`, 'utf8').replace(/\/\*[\s\S]*?\*\//g, '')
    const blocks = [...css.matchAll(new RegExp(`:root\\[data-theme='${theme}'\\]\\s*\\{([^}]*)\\}`, 'g'))].map(m => m[1])
    const values = blocks.flatMap(body => [...body.matchAll(/--color-scheme:\s*([\w-]+)/g)].map(m => m[1]))
    expect(values).toEqual([scheme])
  })

  it('choosing the fallback tab shown for a saved unknown id writes nothing, so the saved id stays', () => {
    render(<SettingsSlot viewId="v1" slotId="s1" tab="from_the_future" />)
    fireEvent.click(tabOf('general'))
    expect(fireAndForget).not.toHaveBeenCalled()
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
    // A second openable id outside the shell's list is cast past the type, so this block does not lean on the production tabs.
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
