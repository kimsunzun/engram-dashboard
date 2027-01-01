// ConnectionNotice — the connection band (TRD S36 §3-4 · ADR-0134 decision 4). Guards: the shell's band is drawn with the right words, "reconnect" does what it says (main window only), and the user is never stuck under a band they cannot close.

import { act, cleanup, fireEvent, render, screen } from '@testing-library/react'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'

import type { Band } from '../../../src-tauri/bindings/Band'
import type { ConnectionState } from '../../api/agentClient'

// Stand in for the agentClient singleton with a minimal surface — only the subscription notification, no real transport/IPC. ★vi.hoisted required★: the vi.mock factory is hoisted above ordinary top-level variables.
const { listeners, fake, control } = vi.hoisted(() => {
  const listeners = new Set<(state: string) => void>()
  const fake = {
    connectionState: 'down' as string,
    connectionBand: null as unknown,
    connectionError: null as string | null,
    onConnectionStateChange(cb: (state: string) => void) {
      listeners.add(cb)
      cb(fake.connectionState)
      return () => {
        listeners.delete(cb)
      }
    },
  }
  const control = { start: vi.fn(async () => undefined as unknown) }
  return { listeners, fake, control }
})

vi.mock('../../api/clientFactory', () => ({
  agentClient: fake,
  getDaemonControl: () => control,
}))

import ConnectionNotice, { RECONNECTING_AFTER_MS } from './ConnectionNotice'
import { register } from '../../commands/registry'
import { NoPcAdded } from '../../slots/settings/phoneLink/NoPcAdded'
import { PHONE_ID, phoneState } from '../../slots/settings/phoneLink/testing/phoneLinkState'
import { usePhoneLinkStore } from '../../store/phoneLinkStore'
import type { PhoneLinkState } from '../../../src-tauri/bindings/PhoneLinkState'
import { SHOW_AFTER_MS } from '../ui/daemonWait'
import { forgetNotices, raised } from '../ui/testing/notices'
import { setLanguage } from '../../i18n'
import { en } from '../../i18n/en'
import { useLanguage } from '../../i18n/react'
import { ko } from '../../i18n/ko'

const PLAIN: Band = { kind: 'not_connected', refused: false }
const REFUSED: Band = { kind: 'not_connected', refused: true }
const VERSION: Band = { kind: 'version', can_stop: true }
const VERSION_FIXED: Band = { kind: 'version', can_stop: false }
const VOLUME: Band = { kind: 'volume', unreadable: false }

// Subscription notifications come from outside React, so they are wrapped in act (the Tauri event callback has the same shape in production).
function emit(state: ConnectionState, band: Band | null, error: string | null = null) {
  act(() => {
    fake.connectionState = state
    fake.connectionBand = band
    fake.connectionError = error
    for (const cb of [...listeners]) cb(state)
  })
}

function deferred<T>() {
  let resolve!: (value: T) => void
  let reject!: (err: unknown) => void
  const promise = new Promise<T>((res, rej) => {
    resolve = res
    reject = rej
  })
  return { promise, resolve, reject }
}

const buttonNames = () => screen.getAllByRole('button').map(b => b.getAttribute('aria-label') ?? b.textContent)

beforeEach(() => {
  forgetNotices()
  control.start.mockReset()
  control.start.mockImplementation(async () => undefined)
})

afterEach(() => {
  cleanup()
  listeners.clear()
  fake.connectionState = 'down'
  fake.connectionBand = null
  fake.connectionError = null
  usePhoneLinkStore.setState({ link: null, pcSilent: false, dialog: null, saying: 0 })
})

describe('ConnectionNotice — what the band says', () => {
  it('draws nothing without a band, even with a start cause (the shell decides)', () => {
    render(<ConnectionNotice />)
    emit('down', null, 'folder problem')
    expect(screen.queryByRole('alert')).toBeNull()
  })

  it('band ① shows the head and the start cause', () => {
    render(<ConnectionNotice />)
    emit('down', PLAIN, 'cannot write to the data folder (C:\\x): Access is denied. (os error 5) — please extract to a writable location')
    const alert = screen.getByRole('alert')
    expect(alert.getAttribute('data-band')).toBe('not_connected')
    expect(alert.textContent).toContain('Could not connect to the daemon.')
    expect(alert.textContent).toContain('writable location')
  })

  it('band ① without a cause shows the head only', () => {
    render(<ConnectionNotice />)
    emit('down', PLAIN)
    expect(screen.getByRole('alert').firstElementChild?.textContent).toBe('Could not connect to the daemon.')
  })

  it('band ① refused shows the refusal and hides the start cause', () => {
    render(<ConnectionNotice />)
    emit('down', REFUSED, 'folder problem')
    const text = screen.getByRole('alert').textContent
    expect(text).toContain('The daemon refused authentication from this app.')
    expect(text).not.toContain('folder problem')
  })

  it('no PC added is its own sentence and offers no reconnect', () => {
    render(<ConnectionNotice actions />)
    emit('down', { kind: 'no_pc_added' }, 'folder problem')
    const alert = screen.getByRole('alert')
    expect(alert.getAttribute('data-band')).toBe('no_pc_added')
    expect(alert.firstElementChild?.textContent).toBe('No PC added yet.')
    expect(buttonNames()).toEqual(['Dismiss notice'])
  })

  it('band ② shows the version text and never the start cause', () => {
    render(<ConnectionNotice />)
    emit('down', VERSION, 'folder problem')
    const alert = screen.getByRole('alert')
    expect(alert.getAttribute('data-band')).toBe('version')
    expect(alert.firstElementChild?.textContent).toBe(
      'Could not connect to the daemon. The running daemon is a different version from this app. Stop the daemon, then reconnect.',
    )
  })

  it.each([
    ['band ①', PLAIN],
    ['band ②', VERSION],
  ])('without `actions` (popouts · the spare) %s has no button but ✕', (_name, band) => {
    render(<ConnectionNotice />)
    emit('down', band)
    expect(screen.getByRole('alert')).toBeTruthy()
    expect(buttonNames()).toEqual(['Dismiss notice'])
  })
})

describe('ConnectionNotice — 「reconnect」 (main window)', () => {
  it.each([
    ['band ①', PLAIN],
    ['band ① refused', REFUSED],
    ['band ② (can_stop)', VERSION],
    ['band ② (no can_stop)', VERSION_FIXED],
  ])('%s carries 「reconnect」 and ✕, no stop button', (_name, band) => {
    render(<ConnectionNotice actions />)
    emit('down', band)
    expect(buttonNames()).toEqual(['Reconnect', 'Dismiss notice'])
  })

  it('runs DaemonControl.start; the button is off at once and says 「reconnecting…」 once the start has run a second', async () => {
    vi.useFakeTimers({ toFake: ['setTimeout', 'clearTimeout'] })
    const run = deferred<unknown>()
    control.start.mockImplementation(() => run.promise)
    render(<ConnectionNotice actions />)
    emit('down', VERSION)
    fireEvent.click(screen.getByRole('button', { name: 'Reconnect' }))
    expect(control.start).toHaveBeenCalledTimes(1)
    const pressed = screen.getByRole('button', { name: 'Reconnect' })
    expect(pressed.getAttribute('aria-disabled')).toBe('true')
    fireEvent.click(pressed)
    expect(control.start).toHaveBeenCalledTimes(1)
    act(() => void vi.advanceTimersByTime(SHOW_AFTER_MS))
    expect(screen.getByRole('button', { name: 'Reconnecting…' }).getAttribute('aria-disabled')).toBe('true')
    // The band stays while the start runs — the shell holds it.
    expect(screen.getByRole('alert').getAttribute('data-band')).toBe('version')
    await act(async () => {
      run.resolve(undefined)
      await run.promise
    })
    expect(screen.getByRole('button', { name: 'Reconnect' }).getAttribute('aria-disabled')).toBeNull()
    vi.useRealTimers()
  })

  it('the button comes back after a rejected start, which the band stays for: no popup', async () => {
    const run = deferred<unknown>()
    control.start.mockImplementation(() => run.promise)
    const warn = vi.spyOn(console, 'warn').mockImplementation(() => {})
    render(<ConnectionNotice actions />)
    emit('down', PLAIN)
    fireEvent.click(screen.getByRole('button', { name: 'Reconnect' }))
    expect(screen.getByRole('button', { name: 'Reconnect' }).getAttribute('aria-disabled')).toBe('true')
    const boom = new Error('no daemon')
    await act(async () => {
      run.reject(boom)
      await run.promise.catch(() => undefined)
    })
    expect(screen.getByRole('button', { name: 'Reconnect' }).getAttribute('aria-disabled')).toBeNull()
    expect(warn).toHaveBeenCalledWith('[reconnect] refused:', JSON.stringify('no daemon'))
    expect(raised()).toEqual([])
    warn.mockRestore()
  })
})

// ✕ memory = band kind + cause text, cleared on `connected`; and the covering layer's row contract.
describe('ConnectionNotice', () => {
  // The row contract of the covering layer (the `NoticeOverlay` doc) — if `wrap-anywhere` is lost, a long cause pushes the ✕ off screen.
  it('the row has an opaque background and the text field wraps anywhere', () => {
    render(<ConnectionNotice />)
    emit('down', PLAIN, 'folder problem')
    const alert = screen.getByRole('alert')
    expect(alert.className).toContain('bg-[var(--band-danger-bg)]')
    expect(alert.firstElementChild?.className).toMatch(/\bwrap-anywhere\b/)
  })

  it('it disappears on close', () => {
    render(<ConnectionNotice />)
    emit('down', PLAIN, 'folder problem')
    fireEvent.click(screen.getByLabelText('Dismiss notice'))
    expect(screen.queryByRole('alert')).toBeNull()
  })

  // The band sits on the covering layer — if the next notification of the same band revives it, the ✕ is powerless.
  it('after closing, it does not reappear even if notified again for the same reason', () => {
    render(<ConnectionNotice />)
    emit('down', PLAIN, 'folder problem')
    fireEvent.click(screen.getByLabelText('Dismiss notice'))
    emit('reconnecting', PLAIN, 'folder problem')
    expect(screen.queryByRole('alert')).toBeNull()
  })

  it('after closing, a different reason makes it reappear', () => {
    render(<ConnectionNotice />)
    emit('down', PLAIN, 'first reason')
    fireEvent.click(screen.getByLabelText('Dismiss notice'))
    emit('down', PLAIN, 'second reason')
    expect(screen.getByRole('alert').textContent).toContain('second reason')
  })

  it('shows again for a different band kind', () => {
    render(<ConnectionNotice />)
    // ① carrying ②'s own text as its cause — the two bands differ in kind only.
    emit('down', PLAIN, 'The running daemon is a different version from this app. Stop the daemon, then reconnect.')
    fireEvent.click(screen.getByLabelText('Dismiss notice'))
    emit('down', VERSION)
    expect(screen.getByRole('alert').getAttribute('data-band')).toBe('version')
  })

  it('stays closed while the band goes away and comes back without a connection', () => {
    render(<ConnectionNotice />)
    emit('down', PLAIN, 'folder problem')
    fireEvent.click(screen.getByLabelText('Dismiss notice'))
    emit('reconnecting', null)
    emit('down', PLAIN, 'folder problem')
    expect(screen.queryByRole('alert')).toBeNull()
  })

  // ★F3 regression guard★: a recurrence of the same cause after a fix and a connection is the common case.
  it('shows the same band again after a connection', () => {
    render(<ConnectionNotice />)
    const same = 'cannot write to the data folder (C:\\x): Access is denied. (os error 5) — please extract to a writable location'
    emit('down', PLAIN, same)
    fireEvent.click(screen.getByLabelText('Dismiss notice'))
    expect(screen.queryByRole('alert')).toBeNull()

    emit('connected', null)
    expect(screen.queryByRole('alert')).toBeNull()

    emit('down', PLAIN, same)
    expect(screen.getByRole('alert').textContent).toContain('writable location')
  })
})

// ADR-0373: the ✕ memory is built from untranslated inputs, so a language switch does not bring a closed band back.
describe('ConnectionNotice — language switch', () => {
  /** Stands in for `App`, which re-renders the tree on a switch. */
  function Root() {
    useLanguage()
    return <ConnectionNotice />
  }

  afterEach(() => {
    act(() => {
      setLanguage('en')
    })
  })

  it.each([
    ['refused', REFUSED, null],
    ['version', VERSION, null],
    ['a raw start cause', PLAIN, 'folder problem'],
  ] as const)('a dismissed band (%s) stays dismissed across a switch', (_name, band, error) => {
    render(<Root />)
    emit('down', band, error)
    fireEvent.click(screen.getByLabelText('Dismiss notice'))
    expect(screen.queryByRole('alert')).toBeNull()

    act(() => {
      setLanguage('ko')
    })
    emit('reconnecting', band, error)

    expect(screen.queryByRole('alert')).toBeNull()
  })

  // ADR-0399: the volume band is typed, so the open band follows the switch; the start's English text never shows under it.
  it('the volume band follows the switch and never shows the start cause', () => {
    render(<Root />)
    emit('down', VOLUME, 'the data folder (E:/x) is on a drive that does not store file permissions (FAT or exFAT)')
    const alert = screen.getByRole('alert')
    expect(alert.getAttribute('data-band')).toBe('volume')
    expect(alert.firstElementChild?.textContent).toBe('Could not connect to the daemon. The Engram folder is on a drive that cannot keep file permissions (FAT or exFAT). Exit Engram, move the Engram folder (for a portable copy, the whole folder with the exe) to an NTFS drive, then start it again.')

    act(() => {
      setLanguage('ko')
    })

    expect(screen.getByRole('alert').firstElementChild?.textContent).toBe(`${ko.connection.head} ${ko.connection.unprotectedVolumeCause}`)
  })

  it('a band left open follows the switch', () => {
    render(<Root />)
    emit('down', REFUSED)
    expect(screen.getByRole('alert').textContent).toContain(
      'Could not connect to the daemon. The daemon refused authentication from this app.',
    )

    act(() => {
      setLanguage('ko')
    })

    expect(screen.getByRole('alert').textContent).toContain('데몬에 연결하지 못했습니다. 데몬이 이 앱의 인증을 거절했습니다') // hangul-ok
  })
})

// ADR-0554: on a phone the band speaks of the PC. Which button = what helps there.
describe('ConnectionNotice — on a phone', () => {
  const NOT_ADDED: Band = { kind: 'not_added', removed: false }
  const REMOVED: Band = { kind: 'not_added', removed: true }
  const phone = (over: Partial<PhoneLinkState> = {}) => act(() => usePhoneLinkStore.setState({ link: phoneState(over) }))
  const press = async (name: string) => {
    fireEvent.click(screen.getByRole('button', { name }))
    await act(async () => {})
  }
  const commands = { askAgain: vi.fn(async () => undefined as unknown), removePc: vi.fn(async () => undefined as unknown) }
  for (const [name, run] of Object.entries(commands)) register({ id: `phoneLink.${name}`, title: () => name, run: () => run() })
  beforeEach(() => {
    for (const run of Object.values(commands)) run.mockReset().mockResolvedValue(undefined)
  })

  it.each<[string, ConnectionState, Band | null, Partial<PhoneLinkState>, string[]]>([
    ['connecting', 'down', null, {}, []],
    ['no network', 'down', PLAIN, { online: false }, []],
    ['access off', 'down', { kind: 'access_off' }, {}, []],
    ['a PC to update', 'down', { kind: 'other_version', older: 'pc' }, {}, ['Try again']],
    ['one of the two to update', 'down', { kind: 'other_version', older: null }, {}, ['Try again']],
    ['this app to update', 'down', { kind: 'other_version', older: 'app' }, {}, []],
    ['not reached', 'down', PLAIN, { failed_tries: 3 }, ['Try again']],
    ['the phone cannot link', 'down', PLAIN, { endpoint: 'failed' }, ['Try again']],
    ['waiting to be added', 'down', NOT_ADDED, {}, ['Cancel']],
    ['removed', 'down', REMOVED, {}, ['Ask again']],
    ['no PC', 'down', { kind: 'no_pc_added' }, { pc: null }, ['Add PC']],
  ])('%s offers what helps', (_name, state, band, link, buttons) => {
    phone(link)
    render(<ConnectionNotice actions />)
    emit(state, band)
    expect(buttonNames()).toEqual([...buttons, 'Dismiss notice'])
  })

  it('[Try again] is the one start of every reconnect', async () => {
    phone({ failed_tries: 3 })
    render(<ConnectionNotice actions />)
    emit('down', PLAIN)
    await press('Try again')
    expect(control.start).toHaveBeenCalledTimes(1)
  })

  it('removed: [Ask again] asks, and nothing dials beside it', async () => {
    phone()
    render(<ConnectionNotice actions />)
    emit('down', REMOVED)
    await press('Ask again')
    expect(commands.askAgain).toHaveBeenCalledTimes(1)
    expect(control.start).not.toHaveBeenCalled()
  })

  it('waiting shows the whole ID to look for; [Cancel] takes the PC off, and a change that could not be saved is said in the popup', async () => {
    phone()
    render(<ConnectionNotice actions />)
    emit('down', NOT_ADDED)
    expect(screen.getByTestId('band-phone-id').textContent!.replace(/ /g, '')).toBe(PHONE_ID)
    const warn = vi.spyOn(console, 'warn').mockImplementation(() => {})
    commands.removePc.mockRejectedValueOnce('disk full')
    await press('Cancel')
    expect(warn).toHaveBeenCalledWith('[cancel] refused:', JSON.stringify('disk full'))
    expect(raised()).toEqual([en.ui.commandFailed])
    await press('Cancel')
    expect(commands.removePc).toHaveBeenCalledTimes(2)
    vi.restoreAllMocks()
  })

  it('a link that is up says nothing on Android\'s word alone; with a silent PC it says there is no internet', () => {
    phone({ online: false })
    render(<ConnectionNotice actions />)
    emit('connected', null)
    expect(screen.queryByRole('alert')).toBeNull()
    act(() => usePhoneLinkStore.setState({ pcSilent: true }))
    expect(screen.getByRole('alert').textContent).toContain('No internet connection.')
  })

  it('a loss shows only once it has lasted; a shorter one never does', () => {
    vi.useFakeTimers()
    try {
      phone()
      render(<ConnectionNotice actions />)
      const wait = (ms: number) => act(() => vi.advanceTimersByTime(ms))
      emit('connected', null)
      emit('reconnecting', null)
      wait(RECONNECTING_AFTER_MS - 1)
      expect(screen.queryByRole('alert')).toBeNull()
      emit('connected', null)
      wait(RECONNECTING_AFTER_MS)
      expect(screen.queryByRole('alert')).toBeNull()
      emit('reconnecting', null)
      wait(RECONNECTING_AFTER_MS)
      expect(screen.getByRole('alert').textContent).toContain('Reconnecting…')
    } finally {
      vi.useRealTimers()
    }
  })

  it('closed for one PC, the same band shows again for another', () => {
    phone()
    render(<ConnectionNotice actions />)
    emit('down', NOT_ADDED)
    fireEvent.click(screen.getByLabelText('Dismiss notice'))
    emit('down', NOT_ADDED)
    expect(screen.queryByRole('alert')).toBeNull()
    phone({ pc: { ...phoneState().pc!, id: 'f'.repeat(64) } })
    expect(screen.getByRole('alert').getAttribute('data-band')).toBe('not_added')
  })

  it('leaves "No PC added yet" to an empty screen in sight, and takes it over when that goes', () => {
    phone({ pc: null })
    const { rerender } = render(<><NoPcAdded /><ConnectionNotice actions /></>)
    emit('down', { kind: 'no_pc_added' })
    expect(screen.queryByRole('alert')).toBeNull()
    fireEvent.click(screen.getByTestId('no-pc-add'))
    expect(usePhoneLinkStore.getState().dialog).toEqual({ kind: 'add' })
    rerender(<><ConnectionNotice actions /></>)
    expect(screen.getByRole('alert').textContent).toContain('No PC added yet.')
  })
})
