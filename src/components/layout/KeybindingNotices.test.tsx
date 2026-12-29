// The command-failure bands (one per key and command, or per command for a click) and the keybindings-file band.

import { act, cleanup, fireEvent, render, screen } from '@testing-library/react'
import { afterEach, beforeEach, describe, expect, it } from 'vitest'

import { fakeKeybindingsClient } from '../../api/testing/fakeKeybindingsClient'
import { __resetRegistryForTest, register } from '../../commands/registry'
import { setLanguage, t } from '../../i18n'
import { __resetKeyFailuresForTest, reportKeyFailure } from '../../keymap/keyFailures'
import { FailureNotices } from './FailureNotices'
import { KeybindingsFileNotice } from './KeybindingNotices'
import NoticeOverlay from './NoticeOverlay'

beforeEach(() => {
  __resetRegistryForTest()
  __resetKeyFailuresForTest()
  register({ id: 'tab.next', title: () => t('tab.next'), run: () => {} })
})

afterEach(() => {
  cleanup()
  act(() => setLanguage('en'))
})

describe('the command-failure bands', () => {
  it('one band per key and command, naming the key, the title and the error; a repeat updates it; ✕ closes it', () => {
    render(<FailureNotices />)
    act(() => reportKeyFailure({ key: 'Ctrl+Tab', commandId: 'tab.next', message: 'first' }))
    act(() => reportKeyFailure({ key: 'Ctrl+Tab', commandId: 'tab.next', message: 'second' }))
    const bands = screen.getAllByRole('alert')
    expect(bands).toHaveLength(1)
    expect(bands[0].textContent).toContain(t('keybindings.keyRunFailed', { key: 'Ctrl+Tab', command: t('tab.next'), error: 'second' }))
    fireEvent.click(screen.getByLabelText(t('keybindings.dismissKeyRunFailed')))
    expect(screen.queryByRole('alert')).toBeNull()
  })

  it('a failure without a key (a click) names the command and the error, no shortcut; ✕ closes it', () => {
    render(<FailureNotices />)
    act(() => reportKeyFailure({ key: null, commandId: 'tab.next', message: 'refused' }))
    expect(screen.getByRole('alert').firstElementChild?.textContent).toBe(
      t('commandFailure.failed', { command: t('tab.next'), error: 'refused' }),
    )
    fireEvent.click(screen.getByLabelText(t('commandFailure.dismiss')))
    expect(screen.queryByRole('alert')).toBeNull()
  })

  it.each([
    ['en', (command: string) => `${command} b.md: left one\nleft two`],
    ['ko', (command: string) => `b.md ${command}: left one\nleft two`],
  ] as const)('what a click left undone (%s): a warning band with its lines, which does not say it failed', (language, text) => {
    act(() => setLanguage(language))
    render(<FailureNotices />)
    act(() => reportKeyFailure({ key: null, commandId: 'tab.next', message: 'left one\nleft two', done: 'b.md' }))
    const band = screen.getByRole('alert')
    expect(band.firstElementChild?.textContent).toBe(text(t('tab.next')))
    expect(band.className).toContain('bg-[var(--band-warning-bg)]')
    expect(band.querySelector('.whitespace-pre-line')).not.toBeNull()
  })

  // settings-ui rule 6: no answer is not a failure.
  it.each(['en', 'ko'] as const)('no answer (%s): a warning band says the command may still finish, for a click and a key; a later failure replaces it', language => {
    act(() => setLanguage(language))
    render(<FailureNotices />)
    act(() => reportKeyFailure({ key: null, commandId: 'tab.next', message: null }))
    act(() => reportKeyFailure({ key: 'Ctrl+Tab', commandId: 'tab.next', message: null }))
    const bands = screen.getAllByRole('alert')
    expect(bands.map(b => b.firstElementChild?.textContent)).toEqual([
      t('commandFailure.mayFinish', { command: t('tab.next') }),
      t('keybindings.keyRunMayFinish', { key: 'Ctrl+Tab', command: t('tab.next') }),
    ])
    for (const band of bands) expect(band.className).toContain('bg-[var(--band-warning-bg)]')
    act(() => reportKeyFailure({ key: null, commandId: 'tab.next', message: 'refused' }))
    expect(screen.getAllByRole('alert')).toHaveLength(2)
    expect(screen.getAllByRole('alert')[0].className).toContain('bg-[var(--band-danger-bg)]')
  })

  it('switching ui.language with a band open redraws the sentence and the command title in the new language', () => {
    act(() => setLanguage('en'))
    render(<FailureNotices />)
    act(() => reportKeyFailure({ key: 'Ctrl+Tab', commandId: 'tab.next', message: 'boom' }))
    const english = t('keybindings.keyRunFailed', { key: 'Ctrl+Tab', command: t('tab.next'), error: 'boom' })
    expect(screen.getByRole('alert').firstElementChild?.textContent).toBe(english)
    act(() => setLanguage('ko'))
    const korean = t('keybindings.keyRunFailed', { key: 'Ctrl+Tab', command: t('tab.next'), error: 'boom' })
    expect(korean).not.toBe(english)
    expect(screen.getByRole('alert').firstElementChild?.textContent).toBe(korean)
  })

  it('NoticeOverlay renders it after its children, so a call site does not list it', () => {
    render(<NoticeOverlay>{null}</NoticeOverlay>)
    expect(screen.getByTestId('notice-stack').childElementCount).toBe(0)
    act(() => reportKeyFailure({ key: 'F2', commandId: 'x', message: 'm' }))
    expect(screen.getByTestId('notice-stack').contains(screen.getByRole('alert'))).toBe(true)
    cleanup()
    render(
      <NoticeOverlay>
        <div role="status">caller notice</div>
      </NoticeOverlay>,
    )
    const rows = [...screen.getByTestId('notice-stack').children]
    expect(rows.map(r => r.getAttribute('role'))).toEqual(['status', 'alert'])
  })
})

describe('the keymap bands on the notice layer', () => {
  it('a key-run failure is a danger band, the keybindings file a warning band', () => {
    render(
      <>
        <FailureNotices />
        <KeybindingsFileNotice client={fakeKeybindingsClient({ rev: 3, file: 'newer', bindings: [] }).client} />
      </>,
    )
    act(() => reportKeyFailure({ key: 'F2', commandId: 'x', message: 'm' }))
    expect(screen.getByRole('alert').className).toContain('bg-[var(--band-danger-bg)]')
    expect(screen.getByRole('alert').getAttribute('data-key-failure')).toBe('x')
    expect(screen.getByRole('status').className).toContain('bg-[var(--band-warning-bg)]')
    expect(screen.getByRole('status').getAttribute('data-keybindings-file')).toBe('newer')
  })
})

describe('KeybindingsFileNotice', () => {
  it('draws nothing for an ok or missing file without problems', () => {
    const f = fakeKeybindingsClient({ rev: 0, file: 'missing', bindings: [] })
    render(<KeybindingsFileNotice client={f.client} />)
    expect(screen.queryByRole('status')).toBeNull()
    act(() => f.set({ rev: 1, file: 'ok', bindings: [{ key: 'ctrl+tab', command: 'tab.next' }] }))
    expect(screen.queryByRole('status')).toBeNull()
  })

  it('names the count of skipped rows and points to the agent', () => {
    const f = fakeKeybindingsClient({ rev: 1, file: 'ok', bindings: [{ key: 'ctrl+tab', command: 'gone' }, { key: 'a b', command: null }] })
    render(<KeybindingsFileNotice client={f.client} />)
    expect(screen.getByRole('status').firstElementChild?.textContent).toBe(t('keybindings.rowsSkipped', { count: '2' }))
  })

  it.each([
    ['newer', 'keybindings.fileNewer'],
    ['unusable', 'keybindings.fileUnusable'],
    ['oversized', 'keybindings.fileOversized'],
    ['unreadable', 'keybindings.fileUnreadable'],
  ] as const)('file %s shows its sentence', (file, key) => {
    render(<KeybindingsFileNotice client={fakeKeybindingsClient({ rev: 3, file, bindings: [] }).client} />)
    expect(screen.getByRole('status').firstElementChild?.textContent).toBe(t(key))
  })

  it('switching ui.language with the band open redraws it in the new language', () => {
    act(() => setLanguage('en'))
    render(<KeybindingsFileNotice client={fakeKeybindingsClient({ rev: 3, file: 'newer', bindings: [] }).client} />)
    const english = t('keybindings.fileNewer')
    act(() => setLanguage('ko'))
    expect(t('keybindings.fileNewer')).not.toBe(english)
    expect(screen.getByRole('status').firstElementChild?.textContent).toBe(t('keybindings.fileNewer'))
  })

  it('closing hides it until the shell publishes another snapshot', () => {
    const bad = [{ key: 'ctrl+tab', command: 'gone' }]
    const f = fakeKeybindingsClient({ rev: 1, file: 'ok', bindings: bad })
    render(<KeybindingsFileNotice client={f.client} />)
    fireEvent.click(screen.getByLabelText(t('keybindings.dismissFileNotice')))
    expect(screen.queryByRole('status')).toBeNull()
    act(() => f.set({ rev: 2, file: 'ok', bindings: bad }))
    expect(screen.getByRole('status')).not.toBeNull()
  })
})
