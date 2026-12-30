// ADR-0462 · ADR-0493: the Agents tab — the reset of hidden confirmations over the real settings client (only the Tauri IPC is fake),
//   and the section of the preset attached to new agents (its picker's own tests: `NewAgentPresetPicker.test.tsx`).
// The client is one module instance for the file, so each push carries a higher `rev`, and the not-yet-received case runs first.

import { act, cleanup, fireEvent, render, screen, waitFor } from '@testing-library/react'
import { afterEach, beforeAll, describe, expect, it, vi } from 'vitest'

const ipc = vi.hoisted(() => ({
  handler: null as null | ((payload: unknown) => void),
  invoke: vi.fn(),
}))
vi.mock('../../../api/settingsClient', async importOriginal => {
  const real = await importOriginal<typeof import('../../../api/settingsClient')>()
  return {
    ...real,
    settingsClient: real.createSettingsClient({
      listen: async (_event, handler) => {
        ipc.handler = handler
        return () => {}
      },
      invoke: <T,>(cmd: string, args?: Record<string, unknown>) => ipc.invoke(cmd, args) as Promise<T>,
    }),
  }
})

const daemon = vi.hoisted(() => ({ newAgentPreset: async (): Promise<unknown> => ({ set: false }) }))
vi.mock('../../../api/clientFactory', () => ({
  agentClient: {
    busCommand: async (name: string) => {
      if (name === 'agent.newAgentPreset') return daemon.newAgentPreset()
      throw new Error(`unexpected ${name}`)
    },
    onLibraryChanged: () => () => {},
  },
}))

import { settingsClient } from '../../../api/settingsClient'
import { FailureNotices } from '../../../components/layout/FailureNotices'
import { t } from '../../../i18n'
import { useAgentStore } from '../../../store/agentStore'
import { askedLeave, confirmLeave, registrationOf } from '../leaveCheck'
import LeavePrompt from '../LeavePrompt'
import { __resetSettingFailuresForTest } from '../settingFailures'
import { SettingsPanelHost } from '../SettingsPanelHost'
import AgentsTab from './AgentsTab'

const bands = () => [...document.querySelectorAll('[data-setting-failure="confirm.hidden"]')].map(band => band.firstElementChild!.textContent)

let rev = 0
const push = (value: string) =>
  act(() => {
    ipc.handler!({ rev: ++rev, items: [{ key: 'confirm.hidden', value, is_default: value === '' }] })
  })
const button = () => screen.getByTestId('settings-reset-hidden') as HTMLButtonElement
// Off = `aria-disabled`, never `disabled` (focus stays on the button — AgentsTab header).
const off = () => button().getAttribute('aria-disabled') === 'true'

beforeAll(async () => {
  ipc.invoke.mockImplementation(async (cmd: string) => {
    if (cmd === 'settings_get') return { rev: 0, items: [] }
    throw new Error(`unexpected ${cmd}`)
  })
  settingsClient.install()
  await waitFor(() => expect(ipc.handler).not.toBeNull())
  await waitFor(() => expect(ipc.invoke).toHaveBeenCalledWith('settings_get', undefined))
})

afterEach(() => {
  cleanup()
  __resetSettingFailuresForTest()
})

describe('AgentsTab', () => {
  it('before the value arrives the reset button is off and "None hidden" is not claimed', () => {
    render(<AgentsTab />)
    expect(off()).toBe(true)
    expect(screen.queryByTestId('settings-none-hidden')).toBeNull()
  })

  it('shows the confirmation section and the preset attached to new agents with its line and its picker', async () => {
    render(<AgentsTab />)
    expect(screen.getByRole('region', { name: t('settings.confirmations') })).toBeTruthy()
    const presetSection = screen.getByRole('region', { name: t('settings.newAgents') })
    expect(presetSection.textContent).toContain(t('settings.newAgentPreset') + t('presetEditorC.pickerHint'))
    const picker = screen.getByTestId('new-agent-preset-button')
    expect(presetSection.contains(picker)).toBe(true)
    await waitFor(() => expect(picker.textContent).toContain(t('presetEditorC.pickerDefault')))
    expect(button().textContent).toBe(t('settings.reset'))
    expect(screen.getByTestId('settings-reset').textContent).toContain(t('settings.resetHidden'))
  })

  // ADR-0554
  it('with another daemon the preset of the first one is gone until the new one answers', async () => {
    const first = daemon.newAgentPreset
    daemon.newAgentPreset = async () => ({ set: true, preset: 'team/mine.yaml' })
    try {
      render(<AgentsTab />)
      const shown = () => screen.getByTestId('new-agent-preset-button').textContent
      await waitFor(() => expect(shown()).toContain('mine'))
      daemon.newAgentPreset = () => new Promise(() => {})
      act(() => useAgentStore.getState().daemonReplaced())
      expect(shown()).toContain(t('presetEditorC.pickerLoading'))
    } finally {
      daemon.newAgentPreset = first
    }
  })

  it('with none hidden the button is disabled and says "None hidden"', () => {
    push('')
    render(<AgentsTab />)
    expect(off()).toBe(true)
    expect(screen.getByTestId('settings-none-hidden').textContent).toBe(t('settings.noneHidden'))
    ipc.invoke.mockClear()
    fireEvent.click(button())
    expect(ipc.invoke).not.toHaveBeenCalled()
  })

  it('with ids hidden the button sends settings_reset confirm.hidden and goes off with "None hidden" on the answer, keeping focus on the button', async () => {
    push('detach-default,mount-remove')
    render(<AgentsTab />)
    expect(off()).toBe(false)
    expect(screen.queryByTestId('settings-none-hidden')).toBeNull()
    ipc.invoke.mockImplementationOnce(async () => ({
      rev: ++rev,
      reset: ['confirm.hidden'],
      changed: [{ key: 'confirm.hidden', value: '', is_default: true }],
    }))
    button().focus()
    fireEvent.click(button())
    expect(ipc.invoke).toHaveBeenLastCalledWith('settings_reset', { key: 'confirm.hidden' })
    await waitFor(() => expect(screen.getByTestId('settings-none-hidden')).toBeTruthy())
    expect(off()).toBe(true)
    // jsdom does not move focus off a disabled element, so the `disabled` check is what fails if the button goes back to `disabled`.
    expect(button().disabled).toBe(false)
    expect(document.activeElement).toBe(button())
    expect(screen.getByTestId('settings-agents').contains(document.activeElement)).toBe(true)
  })

  it('a value the LLM writes elsewhere turns the button on (the notice path)', () => {
    render(<AgentsTab />)
    expect(off()).toBe(true)
    push('mount-remove')
    expect(off()).toBe(false)
  })

  // T-234: the tray Quit's "Don't ask again" lives in the same set, so the reset covers it and "None hidden" is not claimed.
  it('with only the tray Quit hidden the button is on and "None hidden" is not claimed', () => {
    push('app.quit')
    render(<AgentsTab />)
    expect(off()).toBe(false)
    expect(screen.queryByTestId('settings-none-hidden')).toBeNull()
  })

  it('a leave of the panel waits for the reset, the button off until its answer, and says why it was refused, which no band says again', async () => {
    push('detach-default')
    render(
      <SettingsPanelHost slotId="s1">
        <FailureNotices />
        <AgentsTab />
        <LeavePrompt label="main" />
      </SettingsPanelHost>,
    )
    let refuse = (_why: string) => {}
    ipc.invoke.mockImplementationOnce(() => new Promise((_resolve, reject) => (refuse = reject)))
    fireEvent.click(button())
    expect([registrationOf('s1')!.inFlight().length, off()]).toEqual([1, true])
    await act(async () => void confirmLeave(['s1']))
    await act(async () => refuse('disk full'))
    const line = t('settings.resetFailed', { error: 'disk full' })
    expect(screen.getByTestId('leave-prompt-error').textContent).toBe(line)
    act(() => askedLeave()!.settle(false))
    expect(bands()).toEqual([])
    expect(screen.getByTestId('settings-reset').textContent).not.toContain(line)
    expect([registrationOf('s1')!.inFlight().length, off()]).toEqual([0, false])
  })

  // ADR-0519: logged under the name of this action.
  it('a refused reset is said in a band, not in its row, is logged once and leaves the button usable; the band goes once none is hidden', async () => {
    const warn = vi.spyOn(console, 'warn').mockImplementation(() => {})
    try {
      push('detach-default')
      render(
        <>
          <FailureNotices />
          <AgentsTab />
        </>,
      )
      ipc.invoke.mockImplementationOnce(async () => {
        throw 'could not write the settings file: disk full'
      })
      fireEvent.click(button())
      const alert = await screen.findByRole('alert')
      const line = t('settings.resetFailed', { error: 'could not write the settings file: disk full' })
      expect(alert.firstElementChild!.textContent).toBe(`${t('settings.resetHidden')}: ${line}`)
      expect(screen.getByTestId('settings-reset').textContent).not.toContain(line)
      expect(off()).toBe(false)
      expect(warn.mock.calls).toEqual([['[resetHidden] refused:', JSON.stringify('could not write the settings file: disk full')]])
      push('detach-default,mount-remove')
      expect(screen.queryByRole('alert')).not.toBeNull()
      push('')
      expect(screen.queryByRole('alert')).toBeNull()
      push('detach-default')
      expect(screen.queryByRole('alert')).toBeNull()
    } finally {
      warn.mockRestore()
    }
  })

  it('none hidden any more by the time the refusal comes: no band', async () => {
    const warn = vi.spyOn(console, 'warn').mockImplementation(() => {})
    try {
      push('detach-default')
      render(
        <>
          <FailureNotices />
          <AgentsTab />
        </>,
      )
      let refuse = (_why: string) => {}
      ipc.invoke.mockImplementationOnce(() => new Promise((_resolve, reject) => (refuse = reject)))
      fireEvent.click(button())
      push('')
      await act(async () => refuse('disk full'))
      expect(warn).toHaveBeenCalledTimes(1)
      expect(screen.queryByRole('alert')).toBeNull()
    } finally {
      warn.mockRestore()
    }
  })
})
