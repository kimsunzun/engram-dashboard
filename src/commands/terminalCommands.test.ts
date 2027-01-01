// The clipboard keys of a terminal (ADR-0584): the rows of each platform, which row a press lands on, a held copy, and who may run them. The terminal is a
//   stand-in; pasting itself is measured in `components/slot/terminal/useTerminalPaste.test.tsx`.

import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'

import { fakeKeybindingsClient, keybindingsSnapshot } from '../api/testing/fakeKeybindingsClient'
import { registerTerminal, type PasteTarget, type TerminalClipboard } from '../components/slot/terminal/terminals'
import { __resetKeyFailuresForTest, keyFailures } from '../keymap/keyFailures'
import { __resetDefaultKeybindingsForTest, defaultKeyRows, indexRows, judgeUserRows, registerDefaultKeybindings } from '../keymap/rows'
import { handleKeydown, installKeybindings } from './keybindings'
import { areaChain } from '../keymap/areas'
import { keyForCommand } from '../keymap/labels'
import { fireAndForget } from './dispatch'
import { run } from './registry'
import { buildSlotMenu, type SlotMenuCtx } from './slotMenu'
import { terminalKeyRows } from './terminalCommands'

const shell = vi.hoisted(() => ({ invoke: vi.fn<(command: string) => Promise<string>>() }))
const WINDOWS = { windows: true, mac: false, phone: false }
const LINUX = { windows: false, mac: false, phone: false }

vi.mock('../api/clientFactory', () => ({ agentClient: {}, getAgentClient: vi.fn() }))
vi.mock('@tauri-apps/api/core', async importOriginal => ({
  ...(await importOriginal<typeof import('@tauri-apps/api/core')>()),
  invoke: (command: string) => shell.invoke(command),
}))

let selected = ''
let powerShell = false
let target: PasteTarget | null = null
const terminal = {
  hasSelection: () => selected !== '',
  // As xterm copies: without the blanks at the end.
  selection: () => selected.trimEnd(),
  clearSelection: vi.fn(() => {
    selected = ''
  }),
  pasteTarget: () => target,
  paste: vi.fn(),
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
  target = { agentId: 'a1', run: 1 }
  vi.clearAllMocks()
  __resetKeyFailuresForTest()
  writeText.mockResolvedValue()
  Object.defineProperty(navigator, 'clipboard', { configurable: true, value: { writeText } })
  document.body.innerHTML = '<div class="engram-slot-frame" data-slot-id="s1"><div id="holder"><div class="xterm"><textarea></textarea></div></div></div><div data-slot-id="chat"></div>'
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
async function press(key: string, repeat = false): Promise<'app' | 'browser' | 'program'> {
  const parts = key.split('+')
  const base = parts.pop()!
  const e = new KeyboardEvent('keydown', {
    key: base === 'insert' ? 'Insert' : parts.includes('shift') ? base.toUpperCase() : base,
    code: base === 'insert' ? 'Insert' : `Key${base.toUpperCase()}`,
    ctrlKey: parts.includes('ctrl'),
    shiftKey: parts.includes('shift'),
    repeat,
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

describe("the menu of a terminal's slot", () => {
  const ctx = (at: Partial<SlotMenuCtx> = {}): SlotMenuCtx => ({ viewId: 'v1', slotId: 's1', agentId: 'a1', ...at })
  const settled = () => new Promise(resolve => setTimeout(resolve, 0))
  /** A click on the entry, as the menu runs it. */
  async function click(id: string, slotId = 's1'): Promise<void> {
    fireAndForget(id, { viewId: 'v1', slotId, agentId: 'a1' })
    await settled()
  }

  it('offers both only where a terminal is shown, each as far as it can do something', () => {
    const rows = (at: SlotMenuCtx) =>
      buildSlotMenu('agent', at)
        .filter(i => i.id.startsWith('terminal.'))
        .map(i => [i.id, i.enabled?.(at)])
    expect(rows(ctx())).toEqual([])
    expect(rows(ctx({ terminal: { selected: false, takesPaste: true } }))).toEqual([['terminal.copy', false], ['terminal.paste', true]])
    expect(rows(ctx({ terminal: { selected: true, takesPaste: false } }))).toEqual([['terminal.copy', true], ['terminal.paste', false]])
  })

  it('Copy copies and keeps the selection', async () => {
    selected = 'text'
    await click('terminal.copy')
    expect(writeText.mock.calls).toEqual([['text']])
    expect(terminal.clearSelection).not.toHaveBeenCalled()
  })

  it('the slot of a caller that spells its id in capitals', async () => {
    const id = '0f8fad5b-d9cb-469f-a165-70867728950e'
    document.querySelector<HTMLElement>('[data-slot-id="s1"]')!.dataset.slotId = id
    selected = 'text'
    await click('terminal.copy', id.toUpperCase())
    expect(writeText.mock.calls).toEqual([['text']])
  })

  it('Paste hands the text over for whom the terminal showed at the click', async () => {
    let answer = (_text: string) => {}
    shell.invoke.mockReturnValue(new Promise(resolve => (answer = resolve)))
    const pressedFor = target
    await click('terminal.paste')
    target = { agentId: 'other', run: 2 }
    answer('a\nb')
    await settled()
    expect(terminal.paste.mock.calls).toEqual([['a\nb', pressedFor]])
    expect(shell.invoke.mock.calls).toEqual([['plugin:clipboard-manager|read_text']])
  })

  it('Paste of an empty clipboard goes the same way: a program may read the picture there itself', async () => {
    shell.invoke.mockRejectedValue('Clipboard is empty')
    await click('terminal.paste')
    expect(terminal.paste.mock.calls).toEqual([['', target]])
    expect(keyFailures()).toEqual([])
  })

  it('a clipboard that cannot be read is told, and nothing is pasted', async () => {
    const warn = vi.spyOn(console, 'warn').mockImplementation(() => {})
    shell.invoke.mockRejectedValue('held by another party')
    await click('terminal.paste')
    expect(keyFailures()).toMatchObject([{ key: null, commandId: 'terminal.paste', message: 'the clipboard could not be read' }])
    expect(terminal.paste).not.toHaveBeenCalled()
    warn.mockRestore()
  })

  it('the clipboard is not even read when nobody takes the paste, or the slot shows no terminal any more', async () => {
    await click('terminal.paste', 'chat')
    await click('terminal.copy', 'chat')
    target = null
    await click('terminal.paste')
    expect(shell.invoke).not.toHaveBeenCalled()
    expect(writeText).not.toHaveBeenCalled()
    expect(keyFailures()).toEqual([])
  })

  it.each([
    ['Windows', WINDOWS, ['ctrl+shift+c', 'ctrl+v']],
    ['Linux', LINUX, ['ctrl+shift+c', 'ctrl+shift+v']],
  ])('%s: the keys shown are those of VS Code\'s menu', (_name, at, keys) => {
    start(at)
    const shown = (user: unknown[] = []) => {
      const rows = [...defaultKeyRows(), ...judgeUserRows(user).rows]
      return ['terminal.copy', 'terminal.paste'].map(id => keyForCommand(id, areaChain(input), rows, indexRows(rows)))
    }
    expect(shown()).toEqual(keys)
    expect(shown([{ key: 'ctrl+v', area: 'terminal', command: null }])).toEqual(['ctrl+shift+c', 'ctrl+shift+v'])
  })
})

describe('who may do what', () => {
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
