// ADR-0548 decision 7, ADR-0589: the General tab — the UI language and the default zoom over the real settings client (only the Tauri IPC is fake) and the real applier.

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

// The real client looks for the shell at import and warns on the real clock while it retries: a line too many in the counted ones below.
vi.mock('../../../api/clientFactory', () => ({ agentClient: {} }))

import { settingsClient } from '../../../api/settingsClient'
import { FailureNotices } from '../../../components/layout/FailureNotices'
import { setLanguage } from '../../../i18n'
import { en } from '../../../i18n/en'
import { ko } from '../../../i18n/ko'
import { installLanguageApplier } from '../../../i18n/languageSetting'
import { pressButton } from '../../../components/ui/testing/pressButton'
import { askedLeave, confirmLeave, registrationOf } from '../leaveCheck'
import LeavePrompt from '../LeavePrompt'
import { __resetSettingFailuresForTest } from '../settingFailures'
import { SettingsPanelHost } from '../SettingsPanelHost'
import GeneralTab from './GeneralTab'

/** The bands about settings, by setting and text. */
const bands = () => [...document.querySelectorAll('[data-setting-failure]')].map(band => [band.getAttribute('data-setting-failure'), band.firstElementChild!.textContent])

let rev = 0
const select = () => screen.getByTestId('settings-language-select')
const choose = async (name: string) => {
  fireEvent.click(select())
  await act(async () => {
    fireEvent.click(await screen.findByRole('menuitemcheckbox', { name }))
  })
}

beforeAll(async () => {
  ipc.invoke.mockImplementation(async (cmd: string) => {
    if (cmd === 'settings_get') return { rev: 0, items: [] }
    throw new Error(`unexpected ${cmd}`)
  })
  settingsClient.install()
  await waitFor(() => expect(ipc.invoke).toHaveBeenCalledWith('settings_get', undefined))
  installLanguageApplier()
})
afterEach(() => {
  cleanup()
  __resetSettingFailuresForTest()
  act(() => setLanguage('en'))
})

describe('GeneralTab', () => {
  it('before the value arrives nothing is claimed and the list does not open', () => {
    render(<GeneralTab />)
    expect(select().getAttribute('aria-disabled')).toBe('true')
    fireEvent.click(select())
    expect(screen.queryByRole('menu')).toBeNull()
  })

  it('shows the language in use by its own name; choosing the other one writes ui.language once and the page follows at once', async () => {
    act(() => ipc.handler!({ rev: ++rev, items: [{ key: 'ui.language', value: 'en' }] }))
    render(<GeneralTab />)
    expect(select().textContent).toBe('English')
    expect(screen.getByText(en.settings.language)).toBeTruthy()
    ipc.invoke.mockClear()
    ipc.invoke.mockImplementationOnce(async () => ({ rev: ++rev, key: 'ui.language', value: 'ko', changed: true }))
    const korean = new Intl.DisplayNames(['ko'], { type: 'language' }).of('ko')!
    await choose(korean)
    expect(ipc.invoke.mock.calls).toEqual([['settings_set', { key: 'ui.language', value: 'ko' }]])
    expect(select().textContent).toBe(korean)
    expect(screen.getByText(ko.settings.language)).toBeTruthy()
  })

  it('shows the value the shell answers with, and a later change made elsewhere — also one back to the value before', async () => {
    act(() => ipc.handler!({ rev: ++rev, items: [{ key: 'ui.language', value: 'en' }] }))
    render(<GeneralTab />)
    const korean = new Intl.DisplayNames(['ko'], { type: 'language' }).of('ko')!
    // Another window set English again before this answer: the shell says what is in force.
    ipc.invoke.mockImplementationOnce(async () => ({ rev: ++rev, key: 'ui.language', value: 'en', changed: false }))
    await choose(korean)
    expect(select().textContent).toBe('English')
    ipc.invoke.mockImplementationOnce(async () => {
      const answer = { rev: ++rev, key: 'ui.language', value: 'ko', changed: true }
      ipc.handler!({ rev: rev + 1, items: [{ key: 'ui.language', value: 'en' }] })
      rev += 1
      return answer
    })
    await choose(korean)
    expect(select().textContent).toBe('English')
  })

  it('a second press on the language button closes its list', () => {
    act(() => ipc.handler!({ rev: ++rev, items: [{ key: 'ui.language', value: 'en' }] }))
    render(<GeneralTab />)
    pressButton(select())
    expect([screen.queryByRole('menu') !== null, select().getAttribute('aria-expanded')]).toEqual([true, 'true'])
    pressButton(select())
    expect([screen.queryByRole('menu'), select().getAttribute('aria-expanded')]).toEqual([null, 'false'])
    pressButton(select())
    expect(screen.queryByRole('menu')).not.toBeNull()
  })

  it('a leave of the panel waits for the language being written, and says why it was refused, which no band says again', async () => {
    act(() => ipc.handler!({ rev: ++rev, items: [{ key: 'ui.language', value: 'en' }] }))
    render(
      <SettingsPanelHost slotId="s1">
        <FailureNotices />
        <GeneralTab />
        <LeavePrompt label="main" />
      </SettingsPanelHost>,
    )
    let refuse = (_why: string) => {}
    ipc.invoke.mockImplementationOnce(() => new Promise((_resolve, reject) => (refuse = reject)))
    await choose(new Intl.DisplayNames(['ko'], { type: 'language' }).of('ko')!)
    expect(registrationOf('s1')!.inFlight()).toHaveLength(1)
    await act(async () => void confirmLeave(['s1']))
    await act(async () => refuse('disk full'))
    const line = en.settings.setFailed.replace('{error}', 'disk full')
    expect(screen.getByTestId('leave-prompt-error').textContent).toBe(line)
    expect(registrationOf('s1')!.inFlight()).toEqual([])
    act(() => askedLeave()!.settle(false))
    expect(bands()).toEqual([])
    expect(screen.getByTestId('settings-language').textContent).not.toContain(line)
  })

  // ADR-0519: logged under the name of this setting.
  it('a refused write is said in a band that names the setting, not in the row, is logged once and the language in use stays; the band goes once that language is in use', async () => {
    const warn = vi.spyOn(console, 'warn').mockImplementation(() => {})
    try {
      act(() => ipc.handler!({ rev: ++rev, items: [{ key: 'ui.language', value: 'en' }] }))
      render(
        <>
          <FailureNotices />
          <GeneralTab />
        </>,
      )
      ipc.invoke.mockImplementationOnce(async () => {
        throw 'could not write the settings file: disk full'
      })
      await choose(new Intl.DisplayNames(['ko'], { type: 'language' }).of('ko')!)
      const line = en.settings.setFailed.replace('{error}', 'could not write the settings file: disk full')
      expect(bands()).toEqual([['ui.language', `Language: ${line}`]])
      expect(screen.getByTestId('settings-language').textContent).not.toContain(line)
      expect(select().textContent).toBe('English')
      expect(warn.mock.calls).toEqual([['[language] refused:', JSON.stringify('could not write the settings file: disk full')]])
      act(() => ipc.handler!({ rev: ++rev, items: [{ key: 'ui.language', value: 'ko' }] }))
      expect(bands()).toEqual([])
    } finally {
      warn.mockRestore()
    }
  })
})

describe('GeneralTab: the default zoom', () => {
  const zoom = () => screen.getByTestId('settings-default-zoom-select')
  const line = () => screen.getByTestId('settings-default-zoom').textContent
  const chooseZoom = async (name: string) => {
    fireEvent.click(zoom())
    await act(async () => {
      fireEvent.click(await screen.findByRole('menuitemcheckbox', { name }))
    })
  }
  const at = (value: string) => act(() => ipc.handler!({ rev: ++rev, items: [{ key: 'zoom.default', value }] }))

  it('lists the zoom steps with the one in use, and writes the chosen one once', async () => {
    at('100')
    render(<GeneralTab />)
    expect(zoom().textContent).toBe('100%')
    fireEvent.click(zoom())
    const items = screen.getAllByRole('menuitemcheckbox')
    const percents = [25, 33, 50, 67, 75, 80, 90, 100, 110, 125, 150, 175, 200, 250, 300, 400, 500]
    expect(items.map(item => item.textContent)).toEqual(percents.map(percent => (percent === 100 ? '✓100%' : `${percent}%`)))
    expect(items.map(item => item.getAttribute('aria-checked')).indexOf('true')).toBe(percents.indexOf(100))
    ipc.invoke.mockClear()
    ipc.invoke.mockImplementationOnce(async () => ({ rev: ++rev, key: 'zoom.default', value: '125', changed: true }))
    await act(async () => void fireEvent.click(items[percents.indexOf(125)]))
    expect(ipc.invoke.mock.calls).toEqual([['settings_set', { key: 'zoom.default', value: '125' }]])
    expect(zoom().textContent).toBe('125%')
    at('90')
    expect(zoom().textContent).toBe('90%')
  })

  it('a refused change is said in a band under its own name, in the language in use, and keeps the zoom in use', async () => {
    const warn = vi.spyOn(console, 'warn').mockImplementation(() => {})
    try {
      at('100')
      render(
        <>
          <FailureNotices />
          <GeneralTab />
        </>,
      )
      ipc.invoke.mockImplementationOnce(async () => {
        throw 'disk full'
      })
      await chooseZoom('150%')
      expect(bands()).toEqual([['zoom.default', `Default zoom: ${en.settings.setFailed.replace('{error}', 'disk full')}`]])
      expect(zoom().textContent).toBe('100%')
      act(() => setLanguage('ko'))
      expect(bands()).toEqual([['zoom.default', `${ko.settings.defaultZoom}: ${ko.settings.setFailed.replace('{error}', 'disk full')}`]])
    } finally {
      warn.mockRestore()
    }
  })

  it('has its name and VS Code\'s line in both languages', () => {
    render(<GeneralTab />)
    expect(line()).toContain('Default zoomAdjust the default zoom level for all windows')
    act(() => setLanguage('ko'))
    expect(line()).toContain('기본 확대/축소모든 창의 기본 확대/축소 수준을 조정합니다') // hangul-ok: the Korean UI table
  })

  it('is not there on a phone, whose window cannot be zoomed', () => {
    document.documentElement.dataset.device = 'phone'
    try {
      render(<GeneralTab />)
      expect(select()).toBeTruthy()
      expect(screen.queryByTestId('settings-default-zoom')).toBeNull()
    } finally {
      delete document.documentElement.dataset.device
    }
  })
})
