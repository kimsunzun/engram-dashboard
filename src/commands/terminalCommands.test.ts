// The clipboard keys of a terminal (ADR-0584): the rows of each platform, which row a press lands on, a held copy, and who may run them. The terminal is a
//   stand-in; pasting itself is measured in `components/slot/terminal/useTerminalPaste.test.tsx`.

import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'

import { fakeKeybindingsClient, keybindingsSnapshot } from '../api/testing/fakeKeybindingsClient'
import { registerTerminal, type TerminalClipboard } from '../components/slot/terminal/terminals'
import { __resetKeyFailuresForTest, keyFailures } from '../keymap/keyFailures'
import { __resetDefaultKeybindingsForTest, judgeUserRows, registerDefaultKeybindings } from '../keymap/rows'
import { handleKeydown, installKeybindings } from './keybindings'
import { fireAndForget } from './dispatch'
import { run } from './registry'
import { terminalKeyRows } from './terminalCommands'

const WINDOWS = { windows: true, mac: false, phone: false }
const LINUX = { windows: false, mac: false, phone: false }

vi.mock('../api/clientFactory', () => ({ agentClient: {}, getAgentClient: vi.fn() }))

let selected = ''
let powerShell = false
const terminal = {
  hasSelection: () => selected !== '',
  // As xterm copies: without the blanks at the end.
  selection: () => selected.trimEnd(),
  clearSelection: vi.fn(() => {
    selected = ''
  }),
  pasteKey: vi.fn(),
  shellPastes: () => powerShell,
  pasteByShell: vi.fn(),
} satisfies TerminalClipboard
const writeText = vi.fn<(text: string) => Promise<void>>()
let input: HTMLTextAreaElement
let dispose: (() => void) | undefined

function start(at: { windows: boolean; mac: boolean; phone: boolean }, bindings: unknown[] = []): void {
  dispose?.()
  __resetDefaultKeybindingsForTest()
  registerDefaultKeybindings(terminalKeyRows(at))
  dispose = installKeybindings(fakeKeybindingsClient(keybindingsSnapshot(1, bindings)).client)
}

beforeEach(() => {
  selected = ''
  powerShell = false
  vi.clearAllMocks()
  __resetKeyFailuresForTest()
  writeText.mockResolvedValue()
  Object.defineProperty(navigator, 'clipboard', { configurable: true, value: { writeText } })
  document.body.innerHTML = '<div class="engram-slot-frame" data-slot-id="s1"><div id="holder"><div class="xterm"><textarea></textarea></div></div></div>'
  registerTerminal(document.getElementById('holder')!, terminal)
  input = document.querySelector('textarea')!
  start(WINDOWS)
})
afterEach(() => {
  dispose?.()
  document.body.innerHTML = ''
  Reflect.deleteProperty(navigator, 'clipboard')
})

/** `app` = the app took it · `browser` = the app took it and the browser still pastes · `program` = it goes to xterm. */
async function press(key: string, repeat = false, isComposing = false): Promise<'app' | 'browser' | 'program'> {
  const parts = key.split('+')
  const base = parts.pop()!
  const e = new KeyboardEvent('keydown', {
    key: base === 'insert' ? 'Insert' : parts.includes('shift') ? base.toUpperCase() : base,
    code: base === 'insert' ? 'Insert' : `Key${base.toUpperCase()}`,
    ctrlKey: parts.includes('ctrl'),
    shiftKey: parts.includes('shift'),
    repeat,
    isComposing,
    bubbles: true,
    cancelable: true,
  })
  let taken = false
  input.addEventListener('keydown', ev => (taken = handleKeydown(ev)), { once: true })
  input.dispatchEvent(e)
  await Promise.resolve()
  await Promise.resolve()
  await Promise.resolve()
  return !taken ? 'program' : e.defaultPrevented ? 'app' : 'browser'
}

describe('copy', () => {
  it('Ctrl+C copies a selection and clears it; the next press interrupts', async () => {
    selected = 'text'
    expect(await press('ctrl+c')).toBe('app')
    expect(writeText.mock.calls).toEqual([['text']])
    expect(terminal.clearSelection).toHaveBeenCalledTimes(1)
    expect(await press('ctrl+c')).toBe('program')
    expect(writeText).toHaveBeenCalledTimes(1)
  })

  it('Ctrl+C over a selection of blanks only clears it: nothing to copy, and nothing is interrupted', async () => {
    selected = '   '
    expect(await press('ctrl+c')).toBe('app')
    expect(writeText).not.toHaveBeenCalled()
    expect(terminal.clearSelection).toHaveBeenCalledTimes(1)
    expect(await press('ctrl+c')).toBe('program')
  })

  it('held, a Ctrl+C that copied never interrupts; one that interrupted goes on doing so', async () => {
    selected = 'text'
    expect([await press('ctrl+c'), await press('ctrl+c', true), await press('ctrl+c', true)]).toEqual(['app', 'app', 'app'])
    expect(writeText).toHaveBeenCalledTimes(1)
    expect([await press('ctrl+c'), await press('ctrl+c', true)]).toEqual(['program', 'program'])
  })

  it.each(['ctrl+shift+c', 'ctrl+insert'])('%s copies and keeps the selection; without one it does nothing and goes nowhere', async key => {
    expect(await press(key)).toBe('app')
    expect(writeText).not.toHaveBeenCalled()
    selected = 'text'
    expect(await press(key)).toBe('app')
    expect(writeText.mock.calls).toEqual([['text']])
    expect(terminal.clearSelection).not.toHaveBeenCalled()
  })

  // T-387 (1)
  it('while a syllable is composed the keys copy as well; Ctrl+C without a selection still goes to the program', async () => {
    expect(await press('ctrl+c', false, true)).toBe('program')
    expect(writeText).not.toHaveBeenCalled()
    selected = 'text'
    expect(await press('ctrl+shift+c', false, true)).toBe('app')
    expect(await press('ctrl+insert', false, true)).toBe('app')
    expect(terminal.clearSelection).not.toHaveBeenCalled()
    expect(await press('ctrl+c', false, true)).toBe('app')
    expect(writeText.mock.calls).toEqual([['text'], ['text'], ['text']])
    expect(await press('ctrl+c', false, true)).toBe('program')
  })

  it('a copy the clipboard refused keeps the selection and says so', async () => {
    const warn = vi.spyOn(console, 'warn').mockImplementation(() => {})
    writeText.mockRejectedValue(new Error('denied'))
    selected = 'secret text'
    await press('ctrl+c')
    await vi.waitFor(() => expect(keyFailures()).toHaveLength(1))
    expect(keyFailures()[0]).toMatchObject({ key: 'Ctrl+C', commandId: 'terminal.copy', message: 'the clipboard did not take the text' })
    expect(terminal.clearSelection).not.toHaveBeenCalled()
    expect(JSON.stringify(warn.mock.calls)).not.toContain('secret')
    warn.mockRestore()
  })
})

describe('paste', () => {
  it.each(['ctrl+v', 'ctrl+shift+v', 'shift+insert'])('%s leaves the paste to the browser and does not reach the program', async key => {
    expect(await press(key)).toBe('browser')
    expect(await press(key, true)).toBe('browser')
  })

  it('PowerShell answers Ctrl+V itself, and no other paste key', async () => {
    powerShell = true
    expect(await press('ctrl+v')).toBe('app')
    expect(terminal.pasteByShell).toHaveBeenCalledTimes(1)
    expect(await press('ctrl+shift+v')).toBe('browser')
    expect(await press('shift+insert')).toBe('browser')
    expect(terminal.pasteByShell).toHaveBeenCalledTimes(1)
  })

  it('unbound, Ctrl+V goes to the program, in PowerShell too', async () => {
    start(WINDOWS, [{ key: 'ctrl+v', area: 'terminal', command: null }])
    powerShell = true
    expect(await press('ctrl+v')).toBe('program')
    expect(terminal.pasteByShell).not.toHaveBeenCalled()
  })
})

describe('the rows of a platform', () => {
  it('Linux: Ctrl+C and Ctrl+V are the program\'s, Shift+Insert the browser\'s', async () => {
    start(LINUX)
    selected = 'text'
    for (const key of ['ctrl+c', 'ctrl+v', 'shift+insert', 'ctrl+insert']) expect(await press(key), key).toBe('program')
    expect(await press('ctrl+shift+c')).toBe('app')
    expect(await press('ctrl+shift+v')).toBe('browser')
  })

  it('a phone has them too, and a Ctrl+V that pastes its own clipboard', async () => {
    for (const windows of [false, true]) {
      start({ windows, mac: false, phone: true })
      powerShell = true
      expect(await press('ctrl+v')).toBe('browser')
      expect(await press('ctrl+c')).toBe('program')
      expect(await press('ctrl+shift+v')).toBe('browser')
    }
    expect(terminal.pasteByShell).not.toHaveBeenCalled()
  })

  it('macOS has none', () => {
    expect(terminalKeyRows({ windows: false, mac: true, phone: false })).toEqual([])
  })
})

describe('who may do what', () => {
  it.each(['terminal.copy', 'terminal.paste', 'terminal.pasteByShell'])('%s without a key is refused, a person\'s run too, and the reason says how it is run', async id => {
    selected = 'text'
    powerShell = true
    const warn = vi.spyOn(console, 'warn').mockImplementation(() => {})
    // As a menu entry or a button would run it.
    fireAndForget(id, { viewId: 'v1', slotId: 's1', agentId: 'a1' })
    await vi.waitFor(() => expect(keyFailures()).toHaveLength(1))
    expect(keyFailures()).toMatchObject([{ key: null, commandId: id, message: `[${id}] runs only from a key pressed in a terminal` }])
    expect(writeText).not.toHaveBeenCalled()
    expect(terminal.pasteByShell).not.toHaveBeenCalled()
    warn.mockRestore()
  })

  it.each(['terminal.copy', 'terminal.paste', 'terminal.pasteByShell'])('an agent\'s run of %s is refused with the way it has instead', async id => {
    selected = 'text'
    const context = { human: true, key: { target: input } } as never
    const refused = await Promise.resolve()
      .then(() => run(id, { slotId: 's1' }, context))
      .then(
        () => null,
        (e: unknown) => e as { code: string; message: string },
      )
    expect(refused?.code).toBe('CONFLICT')
    expect(refused?.message).toMatch(/GetSnapshot.*WriteStdin/)
    // ADR-0603 decision 7
    expect(refused?.message).toMatch(/plain terminal .* neither reads nor types/)
    expect(writeText).not.toHaveBeenCalled()
    expect(terminal.pasteByShell).not.toHaveBeenCalled()
  })

  it('copy can be put on another key, a paste cannot; both can be unbound', async () => {
    const row = (command: string | null, key: string) => ({ key, area: 'terminal', command })
    const { rows, problems } = judgeUserRows([
      row('terminal.copy', 'ctrl+shift+y'),
      row('terminal.paste', 'enter'),
      row('terminal.pasteByShell', 'enter'),
      row(null, 'ctrl+shift+v'),
      row(null, 'ctrl+c'),
    ])
    expect(rows.map(r => r.key)).toEqual(['ctrl+shift+y', 'ctrl+shift+v', 'ctrl+c'])
    expect(problems.map(p => [p.index, p.reason])).toEqual([
      [1, 'not_bindable'],
      [2, 'not_bindable'],
    ])
    start(WINDOWS, [row('terminal.copy', 'ctrl+shift+y'), row(null, 'ctrl+c')])
    selected = 'text'
    expect(await press('ctrl+shift+y')).toBe('app')
    expect(writeText).toHaveBeenCalledTimes(1)
    expect(await press('ctrl+c')).toBe('program')
  })
})
