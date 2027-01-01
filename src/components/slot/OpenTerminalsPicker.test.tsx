// "Open terminals…" (ADR-0603): the terminals no slot of this device shows, how a row reads, and what a choice does. The picker's own keys and focus are measured
//   in `AgentMonitoringPicker.test.tsx`, which draws the same part.

import { act, cleanup, fireEvent, render, screen } from '@testing-library/react'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'

vi.mock('../../api/clientFactory', () => ({ agentClient: {}, getAgentClient: vi.fn() }))

import '../../commands/slotContentCommands'
import type { TerminalInfo } from '../../api/types'
import { setLanguage } from '../../i18n'
import { __resetKeyFailuresForTest, keyFailures } from '../../keymap/keyFailures'
import { useSlotFocusRequest } from '../../store/slotFocusRequestStore'
import { useTerminalPickerStore } from '../../store/terminalPickerStore'
import { useTerminalStore } from '../../store/terminalStore'
import { useViewStore } from '../../store/viewStore'
import { resetModalCloseForTest } from '../ui/modalStack'
import OpenTerminalsPicker from './OpenTerminalsPicker'

globalThis.ResizeObserver ||= class {
  observe() {}
  unobserve() {}
  disconnect() {}
} as unknown as typeof ResizeObserver

const at = new Date(2027, 0, 1, 14, 5).getTime()
const terminal = (id: string, shell: TerminalInfo['shell'], cwd: string): TerminalInfo => ({
  id,
  shell,
  cwd,
  cols: 80,
  rows: 24,
  opened_at: at,
  state: { type: 'Running', epoch: 1 },
})
const openTerminal = vi.fn()
const shownTerminals = vi.fn()
const rows = () => [...document.querySelectorAll<HTMLElement>('[data-terminal-candidate]')].map(row => [...row.children].map(cell => cell.textContent))
const empty = () => document.querySelector('[data-terminal-picker-empty]')?.textContent
const open = async () => {
  render(<OpenTerminalsPicker />)
  act(() => useTerminalPickerStore.getState().open('v1', 's1'))
  await act(async () => {})
}

beforeEach(() => {
  resetModalCloseForTest()
  __resetKeyFailuresForTest()
  openTerminal.mockReset().mockImplementation(async (_view, _slot, { terminalId }: { terminalId: string }) => ({ id: terminalId }))
  shownTerminals.mockReset().mockResolvedValue(['b'])
  useViewStore.setState({ openTerminal, shownTerminals, slotGenerations: {} })
  useTerminalStore.setState({ terminals: [terminal('a', 'PowerShell', 'C:/work'), terminal('b', 'Cmd', 'C:/shown'), terminal('c', 'Cmd', 'D:/notes')], loaded: true })
  useSlotFocusRequest.setState({ request: null })
})
afterEach(() => {
  cleanup()
  setLanguage('en')
  useTerminalPickerStore.setState({ target: null, opener: null })
  vi.restoreAllMocks()
})

describe('the picker of open terminals', () => {
  it('asks nothing while it is closed; open it lists those without a slot: shell, folder and when it was opened, in both languages', async () => {
    render(<OpenTerminalsPicker />)
    expect(shownTerminals).not.toHaveBeenCalled()
    cleanup()
    await open()
    expect(rows()).toEqual([
      ['PowerShell', 'C:/work', '1/1, 14:05'],
      ['Command Prompt', 'D:/notes', '1/1, 14:05'],
    ])
    act(() => setLanguage('ko'))
    act(() => useTerminalPickerStore.getState().open('v1', 's1'))
    expect(rows().map(([name]) => name)).toEqual(['PowerShell', '명령 프롬프트']) // hangul-ok
  })

  it('the search goes by the shell and the folder', async () => {
    await open()
    const search = document.querySelector('[data-terminal-picker-search]')!
    fireEvent.change(search, { target: { value: 'prompt' } })
    expect(rows()).toHaveLength(1)
    fireEvent.change(search, { target: { value: 'WORK' } })
    expect(rows().map(([name]) => name)).toEqual(['PowerShell'])
    fireEvent.change(search, { target: { value: 'nothing' } })
    expect(empty()).toBe('No results')
  })

  it('says so when every one got a slot meanwhile, and nothing before the shell has answered', async () => {
    let say!: (ids: string[]) => void
    shownTerminals.mockReturnValue(new Promise(resolve => (say = resolve)))
    await open()
    expect([rows(), empty()]).toEqual([[], ''])
    await act(async () => say(['a', 'b', 'c']))
    expect(empty()).toBe('All open terminals are shown in a slot already.')
  })

  it('on a phone it lists every open one without asking which are shown, and says so when none is', async () => {
    document.documentElement.dataset.device = 'phone'
    try {
      useTerminalStore.setState({ loaded: false, terminals: [] })
      await open()
      expect([rows(), empty()]).toEqual([[], ''])
      act(() => useTerminalStore.getState().setTerminals([]))
      expect(empty()).toBe('No terminals are open on the PC.')
      act(() => useTerminalStore.getState().setTerminals([terminal('a', 'PowerShell', 'C:/work'), terminal('b', 'Cmd', 'C:/shown')]))
      expect(rows().map(([name]) => name)).toEqual(['PowerShell', 'Command Prompt'])
      expect(shownTerminals).not.toHaveBeenCalled()
    } finally {
      delete document.documentElement.dataset.device
    }
  })

  it('a choice shows it in the slot the picker was opened for, which then gets the focus', async () => {
    await open()
    fireEvent.click(document.querySelector('[data-terminal-candidate="c"]')!)
    expect(screen.queryByTestId('open-terminals-picker')).toBeNull()
    await act(async () => {})
    expect(openTerminal.mock.calls).toEqual([['v1', 's1', { terminalId: 'c' }]])
    expect(useSlotFocusRequest.getState().request).toMatchObject({ viewId: 'v1', slotId: 's1', terminalId: 'c' })
  })

  it('one that cannot be shown is told in the band', async () => {
    vi.spyOn(console, 'warn').mockImplementation(() => {})
    openTerminal.mockRejectedValue('no terminal with the id a is open. Nothing was opened.')
    await open()
    fireEvent.click(document.querySelector('[data-terminal-candidate="a"]')!)
    await act(async () => {})
    expect(keyFailures()).toMatchObject([{ commandId: 'slot.fill.openTerminal', message: 'no terminal with the id a is open. Nothing was opened.' }])
  })
})
