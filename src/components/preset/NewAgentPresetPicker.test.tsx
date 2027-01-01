import { act, cleanup, fireEvent, render, screen, within } from '@testing-library/react'
import { afterAll, afterEach, beforeAll, beforeEach, describe, expect, it, vi } from 'vitest'

const daemon = vi.hoisted(() => ({
  busCommand: vi.fn(async (_name: string, _args: unknown): Promise<unknown> => ({})),
  libraryChanged: new Set<() => void>(),
  connection: { state: 'connected', heard: new Set<(state: string) => void>() },
}))
vi.mock('../../api/clientFactory', () => ({
  agentClient: {
    busCommand: (name: string, args: unknown) => daemon.busCommand(name, args),
    onLibraryChanged: (cb: () => void) => {
      daemon.libraryChanged.add(cb)
      return () => daemon.libraryChanged.delete(cb)
    },
    get connectionState() {
      return daemon.connection.state
    },
    onConnectionStateChange: (cb: (state: string) => void) => {
      daemon.connection.heard.add(cb)
      cb(daemon.connection.state)
      return () => daemon.connection.heard.delete(cb)
    },
  },
}))

import { BusCommandError, OutcomeUnknownError } from '../../api/agentClient'
import type { LibraryListOk } from '../../api/busTypes'
import { clearLibraryQueriesForTest, invalidateLibrary, LibraryQueryProvider, useLibraryStatus } from '../../slots/library/libraryQueries'
import { askedLeave, confirmLeave, registrationOf } from '../../slots/settings/leaveCheck'
import LeavePrompt from '../../slots/settings/LeavePrompt'
import { SettingsPanelHost } from '../../slots/settings/SettingsPanelHost'
import { en } from '../../i18n/en'
import { SHOW_AFTER_MS } from '../ui/daemonWait'
import { forgetNotices, raised } from '../ui/testing/notices'
import { BUILT_IN_DEFAULT } from './agentTarget'
import NewAgentPresetPicker, { PICKER_RESULT_CAP } from './NewAgentPresetPicker'
import { SEARCH_DELAY_MS, SEARCH_ROW_HEIGHT, type SearchRow } from './SearchList'
import { answerBack } from '../../device/backLayers'

// The virtual window draws the rows that fit the scroll box's height; jsdom lays nothing out.
const clientHeight = Object.getOwnPropertyDescriptor(HTMLElement.prototype, 'clientHeight')
beforeAll(() => {
  Object.defineProperty(HTMLElement.prototype, 'clientHeight', { configurable: true, get: () => 600 })
})
afterAll(() => {
  if (clientHeight) Object.defineProperty(HTMLElement.prototype, 'clientHeight', clientHeight)
})

const preset = (path: string, description = ''): SearchRow => ({
  path,
  kind: 'Preset',
  name: path.split('/').pop()!,
  references: 0,
  description,
})

let value: { preset?: string | null; set: boolean } | Error | Promise<unknown> = { set: false }
let setAnswer: (args: { preset: string | null }) => unknown = args => ({ preset: args.preset, set: true })
let rows: SearchRow[] = []
const calls = (name: string) => daemon.busCommand.mock.calls.filter(([n]) => n === name).map(([, args]) => args)

async function advance(ms = 0) {
  await act(async () => {
    await vi.advanceTimersByTimeAsync(ms)
  })
}

async function connection(state: string) {
  daemon.connection.state = state
  act(() => daemon.connection.heard.forEach(cb => cb(state)))
  await advance()
}

const slotMenu = vi.fn()

async function mount() {
  // The slot around it, with its own right-click menu.
  render(
    <div onContextMenu={slotMenu}>
      <NewAgentPresetPicker />
    </div>,
  )
  await advance()
}

const button = () => screen.getByTestId('new-agent-preset-button')
const option = (name: string) => screen.getAllByRole('option').find(o => o.textContent?.startsWith(name))!
const pinned = (name: string) => within(screen.getByRole('dialog')).getByRole('button', { name })

async function openAndSearch(text: string) {
  fireEvent.click(button())
  fireEvent.change(screen.getByRole('searchbox', { name: 'Search presets' }), { target: { value: text } })
  await advance(SEARCH_DELAY_MS)
  await advance()
}

beforeEach(() => {
  vi.useFakeTimers({ toFake: ['setTimeout', 'clearTimeout'] })
  forgetNotices()
  value = { set: false }
  setAnswer = args => ({ preset: args.preset, set: true })
  rows = []
  daemon.libraryChanged.clear()
  daemon.connection.state = 'connected'
  daemon.connection.heard.clear()
  slotMenu.mockClear()
  daemon.busCommand.mockReset()
  daemon.busCommand.mockImplementation(async (name, args) => {
    switch (name) {
      case 'agent.newAgentPreset':
        if (value instanceof Error) throw value
        return value
      case 'agent.setNewAgentPreset':
        return setAnswer(args as { preset: string | null })
      case 'library.list': {
        const answer: LibraryListOk = { rows: (args as { query: string | null }).query === null ? [] : rows, folders: [], unavailable: [] }
        return answer
      }
      default:
        throw new Error(`unexpected ${name}`)
    }
  })
})

afterEach(() => {
  cleanup()
  clearLibraryQueriesForTest()
  vi.useRealTimers()
})

describe('NewAgentPresetPicker — "Preset attached to new agents"', () => {
  it('shows labels, not paths: not set = Default (built-in), set to nothing = None, a user preset = its name', async () => {
    await mount()
    expect(button().textContent).toContain('Default (built-in)')
    cleanup()
    value = { preset: null, set: true }
    await mount()
    expect(button().textContent).toContain('None')
    cleanup()
    value = { preset: 'team/starter.yaml', set: true }
    await mount()
    expect(button().textContent).toContain('starter')
    expect(button().textContent).not.toContain('team/')
  })

  it('the popup: None and Default (built-in) above a separator and a search; every other preset only as a result, the pinned Default left out', async () => {
    rows = [preset('team/starter.yaml', 'For new agents'), preset('built-in/presets/default.yaml'), preset('built-in/presets/mine.yaml')]
    await mount()
    await openAndSearch('a')
    expect(calls('library.list').slice(-1)[0]).toEqual({ folder: null, query: 'a', kinds: ['Preset'] })
    const dialog = screen.getByRole('dialog')
    const group = screen.getByRole('group')
    expect([...group.querySelectorAll('button')].map(b => b.textContent)).toEqual(['None', 'Default (built-in)'])
    // The separator comes between the pinned buttons and the search.
    expect(group.compareDocumentPosition(screen.getByRole('separator')) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy()
    const options = screen.getAllByRole('option').map(o => o.textContent)
    expect(options).toHaveLength(2)
    const starter = options.find(o => o?.includes('starter.yaml'))
    expect(starter).toContain('For new agents')
    // ADR-0490: a preset the user made in the built-in mount is an ordinary choice.
    expect(options.some(o => o?.includes('mine.yaml'))).toBe(true)
    expect(pinned('Default (built-in)').getAttribute('aria-pressed')).toBe('true')
    expect(dialog.contains(group)).toBe(true)
  })

  // The daemon's path identity ignores case on Windows: the default preset renamed only in case keeps its role.
  it('a case-only rename of the default preset stays the pinned Default: no second entry, labelled and pressed as Default', async () => {
    rows = [preset('built-in/presets/Default.yaml'), preset('team/starter.yaml')]
    value = { preset: 'built-in/presets/Default.yaml', set: true }
    await mount()
    expect(button().textContent).toContain('Default (built-in)')
    await openAndSearch('a')
    const options = screen.getAllByRole('option').map(o => o.textContent)
    expect(options).toHaveLength(1)
    expect(options[0]).toContain('starter.yaml')
    expect(pinned('Default (built-in)').getAttribute('aria-pressed')).toBe('true')
    expect(pinned('None').getAttribute('aria-pressed')).toBe('false')
  })

  it('a click on a result sets agent.setNewAgentPreset to its path and closes; the button shows the name', async () => {
    rows = [preset('team/starter.yaml')]
    await mount()
    await openAndSearch('star')
    fireEvent.click(option('starter.yaml'))
    expect(screen.queryByRole('dialog')).toBeNull()
    await advance()
    expect(calls('agent.setNewAgentPreset')).toEqual([{ preset: 'team/starter.yaml' }])
    expect(button().textContent).toContain('starter')
  })

  it('None sends null, not an absent field', async () => {
    await mount()
    fireEvent.click(button())
    fireEvent.click(pinned('None'))
    await advance()
    expect(calls('agent.setNewAgentPreset')).toEqual([{ preset: null }])
    expect(button().textContent).toContain('None')
  })

  it('a leave of the settings panel around it waits for the write; no answer is said in the popup and not in its row', async () => {
    let lose = (_why: Error) => {}
    setAnswer = () => new Promise((_resolve, reject) => (lose = reject))
    render(
      <SettingsPanelHost slotId="s1">
        <NewAgentPresetPicker />
      </SettingsPanelHost>,
    )
    await advance()
    expect(registrationOf('s1')!.inFlight()).toEqual([])
    fireEvent.click(button())
    fireEvent.click(pinned('None'))
    const open = registrationOf('s1')!.inFlight()
    expect(open).toHaveLength(1)
    lose(new OutcomeUnknownError('no answer'))
    await advance()
    expect(await open[0]).toBe('noAnswer')
    expect(screen.queryByTestId('settings-new-agent-preset-error')).toBeNull()
    expect(raised()).toEqual([en.ui.commandNoAnswer])
  })

  it('a leave during a write that is refused says so; the row says why', async () => {
    let refuse = (_why: Error) => {}
    setAnswer = () => new Promise((_resolve, reject) => (refuse = reject))
    render(
      <SettingsPanelHost slotId="s1">
        <NewAgentPresetPicker />
        <LeavePrompt label="main" />
      </SettingsPanelHost>,
    )
    await advance()
    fireEvent.click(button())
    fireEvent.click(pinned('None'))
    await act(async () => void confirmLeave(['s1']))
    refuse(new BusCommandError({ code: 'NOT_FOUND', message: 'no such preset', args: { code: 'not-found' } }))
    await advance()
    const line = 'Not changed: the preset is no longer there (moved, renamed or deleted)'
    expect(screen.getByTestId('leave-prompt-error').textContent).toBe(en.ui.commandFailed)
    expect(screen.getByTestId('settings-new-agent-preset').textContent).toContain(line)
    act(() => askedLeave()!.settle(false))
  })

  // ADR-0519
  it('a refusal is logged once, under the name of this setting', async () => {
    const warn = vi.spyOn(console, 'warn').mockImplementation(() => {})
    try {
      setAnswer = () => {
        throw new BusCommandError({ code: 'INTERNAL', message: 'disk full' })
      }
      await mount()
      fireEvent.click(button())
      fireEvent.click(pinned('None'))
      await advance()
      expect(warn.mock.calls).toEqual([['[newAgentPreset] refused:', JSON.stringify('INTERNAL: disk full')]])
    } finally {
      warn.mockRestore()
    }
  })

  // ADR-0607 decision 6
  it.each([
    ['that it is not there', 'NOT_FOUND', 'not-found', 'the preset is no longer there'],
    ['that it is no preset', 'INVALID_ARGUMENT', 'wrong-kind', en.presetEditorC.pickerNotAPreset],
    ['that its path is none', 'INVALID_ARGUMENT', 'item-path-invalid', en.presetEditorC.pickerNotAPreset],
    ['that its folder cannot be read', 'CONFLICT', 'library-unavailable', 'its library folder cannot be read'],
  ])('a refusal about the preset chosen stays in the row: %s', async (_name, code, reason, why) => {
    setAnswer = () => {
      throw new BusCommandError({ code, message: 'x', args: { code: reason } })
    }
    await mount()
    fireEvent.click(button())
    fireEvent.click(pinned('None'))
    await advance()
    expect(screen.getByRole('alert').textContent).toContain(why)
    expect(raised()).toEqual([])
  })

  it.each([
    ['a failed save', () => new BusCommandError({ code: 'INTERNAL', message: 'disk full' }), en.ui.commandFailed],
    ['a refusal with another reason', () => new BusCommandError({ code: 'CONFLICT', message: 'x', args: { code: 'later' } }), en.ui.commandFailed],
    ['no connection', () => new Error('link down'), en.ui.commandFailed],
    ['no answer', () => new OutcomeUnknownError('no answer'), en.ui.commandNoAnswer],
  ])('%s is the app\'s sentence in the popup, and nothing in the row', async (_name, refusal, words) => {
    setAnswer = () => {
      throw refusal()
    }
    await mount()
    fireEvent.click(button())
    fireEvent.click(pinned('None'))
    await advance()
    expect(screen.queryByRole('alert')).toBeNull()
    expect(raised()).toEqual([words])
    expect(button().textContent).toContain('Default (built-in)')
  })

  it('draws at most 100 results', async () => {
    rows = Array.from({ length: 150 }, (_, i) => preset(`team/p${i}.yaml`))
    await mount()
    await openAndSearch('p')
    const inner = screen.getByRole('listbox').firstElementChild as HTMLElement
    expect(inner.style.height).toBe(`${PICKER_RESULT_CAP * SEARCH_ROW_HEIGHT}px`)
  })

  it('a refused write shows under the button and keeps the value', async () => {
    setAnswer = () => {
      throw new BusCommandError({ code: 'NOT_FOUND', message: 'no such preset', args: { code: 'not-found' } })
    }
    await mount()
    fireEvent.click(button())
    fireEvent.click(pinned('None'))
    await advance()
    expect(screen.getByRole('alert').textContent).toBe('Not changed: the preset is no longer there (moved, renamed or deleted)')
    expect(button().textContent).toContain('Default (built-in)')
  })

  it('while a write is out a second choice does not overlap it: it goes after the answer; a spinner shows after a second', async () => {
    await mount()
    let reply: (answer: unknown) => void = () => {}
    setAnswer = () => new Promise(resolve => (reply = resolve))
    fireEvent.click(button())
    fireEvent.click(pinned('None'))
    const spinner = () => screen.getByTestId('settings-new-agent-preset').querySelector('.engram-loading-spinner')
    await advance(SHOW_AFTER_MS - 1)
    expect(document.activeElement).toBe(button())
    expect(spinner()).toBeNull()
    await advance(1)
    expect(spinner()).not.toBeNull()
    fireEvent.click(button())
    fireEvent.click(pinned('Default (built-in)'))
    await advance()
    expect(calls('agent.setNewAgentPreset')).toEqual([{ preset: null }])
    const first = reply
    first({ preset: null, set: true })
    await advance()
    expect(calls('agent.setNewAgentPreset')).toHaveLength(2)
    reply({ preset: BUILT_IN_DEFAULT, set: true })
    await advance()
    expect(button().textContent).toContain('Default (built-in)')
    expect(spinner()).toBeNull()
  })

  it('a write that got no answer reads the value again; a failed read keeps the one shown, and the popup says it', async () => {
    vi.spyOn(console, 'warn').mockImplementation(() => {})
    setAnswer = () => {
      value = new Error('link down')
      throw new OutcomeUnknownError('connection lost')
    }
    await mount()
    const chooseNone = async () => {
      fireEvent.click(button())
      fireEvent.click(pinned('None'))
      await advance()
    }
    await chooseNone()
    expect(raised()).toEqual([en.ui.commandNoAnswer])
    expect(screen.queryByRole('alert')).toBeNull()
    expect(button().textContent).toContain('Default (built-in)')
    forgetNotices()
    setAnswer = () => {
      value = { preset: null, set: true }
      throw new OutcomeUnknownError('connection lost')
    }
    await chooseNone()
    expect(button().textContent).toContain('None')
    expect(raised()).toEqual([])
  })

  it.each([
    ['the old value', { set: false }],
    ['a failure', new Error('link down')],
  ])('a refresh during a write does not undo its reply with %s: it reads once the write has settled', async (_name, during) => {
    await mount()
    let reply: (answer: unknown) => void = () => {}
    setAnswer = () => new Promise(resolve => (reply = resolve))
    fireEvent.click(button())
    fireEvent.click(pinned('None'))
    value = during as typeof value
    act(() => {
      for (const cb of daemon.libraryChanged) cb()
    })
    await advance()
    expect(calls('agent.newAgentPreset')).toHaveLength(1)
    value = { preset: null, set: true }
    reply({ preset: null, set: true })
    await advance()
    expect(calls('agent.newAgentPreset')).toHaveLength(2)
    expect(button().textContent).toContain('None')
    expect(screen.queryByRole('alert')).toBeNull()
  })

  it.each([
    ['accepted', () => ({ preset: null, set: true }), 'None', []],
    [
      'left without an answer',
      () => {
        throw new OutcomeUnknownError('connection lost')
      },
      'Default (built-in)',
      [en.ui.commandNoAnswer],
    ],
  ])('a refresh queued behind a write that is %s keeps the value shown when its read fails', async (_name, outcome, shown, said) => {
    await mount()
    let settle: () => void = () => {}
    setAnswer = () => new Promise<void>(resolve => (settle = resolve)).then(outcome)
    fireEvent.click(button())
    fireEvent.click(pinned('None'))
    act(() => {
      for (const cb of daemon.libraryChanged) cb()
    })
    value = new Error('link down') as typeof value
    settle()
    await advance()
    expect(calls('agent.newAgentPreset')).toHaveLength(2)
    expect(button().textContent).toContain(shown)
    expect(screen.queryByRole('alert')).toBeNull()
    expect(raised()).toEqual(said)
  })

  it.each([
    ['the old value', (settle: { resolve: (a: unknown) => void }) => settle.resolve({ set: false })],
    ['a failure', (settle: { reject: (e: Error) => void }) => settle.reject(new Error('link down'))],
  ])('a read sent before a write and answered after its reply with %s is dropped', async (_name, answerRead) => {
    await mount()
    let settle!: { resolve: (a: unknown) => void; reject: (e: Error) => void }
    value = new Promise((resolve, reject) => (settle = { resolve, reject }))
    act(() => {
      for (const cb of daemon.libraryChanged) cb()
    })
    fireEvent.click(button())
    fireEvent.click(pinned('None'))
    await advance()
    expect(button().textContent).toContain('None')
    answerRead(settle)
    await advance()
    expect(button().textContent).toContain('None')
    expect(screen.queryByRole('alert')).toBeNull()
  })

  it('a read that comes back after a newer choice was answered is dropped', async () => {
    await mount()
    setAnswer = () => {
      throw new OutcomeUnknownError('connection lost')
    }
    let late: (answer: unknown) => void = () => {}
    value = new Promise(resolve => (late = resolve))
    fireEvent.click(button())
    fireEvent.click(pinned('None'))
    await advance()
    expect(calls('agent.newAgentPreset')).toHaveLength(2)
    setAnswer = () => ({ preset: 'team/starter.yaml', set: true })
    fireEvent.click(button())
    fireEvent.click(pinned('Default (built-in)'))
    await advance()
    expect(button().textContent).toContain('starter')
    late({ preset: null, set: true })
    await advance()
    expect(button().textContent).toContain('starter')
  })

  it('the read after no answer, answered after a later one, does not bring its older value back', async () => {
    await mount()
    setAnswer = () => {
      throw new OutcomeUnknownError('connection lost')
    }
    const reads: Array<(answer: unknown) => void> = []
    daemon.busCommand.mockImplementation(async (name, args) => {
      if (name === 'agent.newAgentPreset') return new Promise(resolve => reads.push(resolve))
      if (name === 'agent.setNewAgentPreset') return setAnswer(args as { preset: string | null })
      return { rows: [], folders: [], unavailable: [] }
    })
    fireEvent.click(button())
    fireEvent.click(pinned('None'))
    await advance()
    act(() => {
      for (const cb of daemon.libraryChanged) cb()
    })
    await advance()
    expect(reads).toHaveLength(2)
    reads[1]({ set: false })
    await advance()
    // The older read says None was set; the newer one, already in, says it is not any more.
    reads[0]({ preset: null, set: true })
    await advance()
    expect(button().textContent).toContain('Default (built-in)')
    expect(raised()).toEqual([en.ui.commandNoAnswer])
  })

  it('re-reads the value when the library changed (a relink, rename or delete can re-point it)', async () => {
    await mount()
    value = { preset: 'team/moved.yaml', set: true }
    act(() => {
      for (const cb of daemon.libraryChanged) cb()
    })
    await advance()
    expect(calls('agent.newAgentPreset')).toHaveLength(2)
    expect(button().textContent).toContain('moved')
  })

  it.each([
    ['no connection', new Error('no live daemon (daemon.json names pid 4)')],
    ['a refusal', new BusCommandError({ code: 'INTERNAL', message: 'the daemon says no' })],
  ])('a failed read says so without the words of daemon or shell, which are logged: %s', async (_name, why) => {
    const warn = vi.spyOn(console, 'warn').mockImplementation(() => {})
    value = why
    await mount()
    expect(screen.getByRole('alert').textContent).toBe('The setting could not be read.')
    expect(warn).toHaveBeenCalledWith(expect.stringContaining(why.message))
    warn.mockRestore()
  })

  it('opened while the daemon is gone, it reads the value again once the connection is back, and only then', async () => {
    vi.spyOn(console, 'warn').mockImplementation(() => {})
    daemon.connection.state = 'down'
    value = new Error('no live daemon')
    await mount()
    expect(screen.getByRole('alert')).toBeTruthy()
    value = { preset: 'team/starter.yaml', set: true }
    await connection('reconnecting')
    expect(calls('agent.newAgentPreset')).toHaveLength(1)
    await connection('connected')
    expect(calls('agent.newAgentPreset')).toHaveLength(2)
    expect(button().textContent).toContain('starter')
    expect(screen.queryByRole('alert')).toBeNull()
    cleanup()
    expect(daemon.connection.heard.size).toBe(0)
    vi.restoreAllMocks()
  })

  it('a search that failed without the daemon says so without the shell\'s words, and goes again once the connection is back', async () => {
    await mount()
    const answer = daemon.busCommand.getMockImplementation()!
    daemon.busCommand.mockRejectedValue(new Error('no live daemon'))
    await connection('down')
    await openAndSearch('star')
    const line = () => within(screen.getByRole('dialog')).queryByRole('status')?.textContent
    expect(line()).toBe('The search did not go through.')
    daemon.busCommand.mockImplementation(answer)
    rows = [preset('team/starter.yaml')]
    await connection('connected')
    await advance()
    expect(line()).toBeUndefined()
    expect(option('starter.yaml')).toBeTruthy()
  })

  it.each([
    ['no library screen is there: only the search is read again', false],
    ['a library screen has read everything again already: nothing is read twice', true],
  ])('the connection is back, and %s', async (_name, triggers) => {
    const answer = daemon.busCommand.getMockImplementation()!
    daemon.busCommand.mockImplementation(async (name, args) => (name === 'library.status' ? {} : answer(name, args)))
    // As `useLibraryTriggers` of a library slot, which was there first.
    if (triggers) daemon.connection.heard.add(state => void (state === 'connected' && invalidateLibrary()))
    const Reader = () => <>{useLibraryStatus().isPending}</>
    render(
      <LibraryQueryProvider>
        <Reader />
      </LibraryQueryProvider>,
    )
    await mount()
    await openAndSearch('star')
    const reads = () => [calls('library.status').length, calls('library.list').length]
    expect(reads()).toEqual([1, 1])
    await connection('down')
    await connection('connected')
    await advance()
    expect(reads()).toEqual([triggers ? 2 : 1, 2])
  })

  it('None and Default (built-in) are buttons with tab stops; Enter on one chooses it and the focus goes back to the button', async () => {
    await mount()
    fireEvent.click(button())
    const none = pinned('None')
    expect(none.tagName).toBe('BUTTON')
    expect(none.tabIndex).toBe(0)
    none.focus()
    // A button runs its click on Enter; jsdom does not, so the click stands for it.
    fireEvent.click(none)
    expect(screen.queryByRole('dialog')).toBeNull()
    expect(document.activeElement).toBe(button())
  })

  it('Back closes it and puts the focus back on the button', async () => {
    await mount()
    fireEvent.click(button())
    act(() => void answerBack())
    expect(screen.queryByRole('dialog')).toBeNull()
    expect(document.activeElement).toBe(button())
  })

  it('Esc in the search or on a pinned button closes it and puts the focus back on the button', async () => {
    await mount()
    fireEvent.click(button())
    fireEvent.keyDown(screen.getByRole('searchbox'), { key: 'Escape' })
    expect(screen.queryByRole('dialog')).toBeNull()
    expect(document.activeElement).toBe(button())
    fireEvent.click(button())
    pinned('None').focus()
    fireEvent.keyDown(pinned('None'), { key: 'Escape' })
    expect(screen.queryByRole('dialog')).toBeNull()
    expect(document.activeElement).toBe(button())
  })

  it('a press outside on nothing focusable puts the focus back on the button, not <body>', async () => {
    await mount()
    fireEvent.click(button())
    screen.getByRole('searchbox').blur()
    fireEvent.mouseDown(document.body)
    await advance()
    expect(document.activeElement).toBe(button())
  })

  it('a right-click inside the popup does not open the slot menu', async () => {
    await mount()
    fireEvent.click(button())
    fireEvent.contextMenu(screen.getByRole('searchbox'))
    expect(slotMenu).not.toHaveBeenCalled()
  })

  it('closes on a press outside it; the button toggles it', async () => {
    await mount()
    fireEvent.click(button())
    expect(screen.getByRole('dialog')).toBeTruthy()
    fireEvent.mouseDown(document.body)
    expect(screen.queryByRole('dialog')).toBeNull()
    fireEvent.click(button())
    fireEvent.mouseDown(button())
    fireEvent.click(button())
    expect(screen.queryByRole('dialog')).toBeNull()
  })
})
