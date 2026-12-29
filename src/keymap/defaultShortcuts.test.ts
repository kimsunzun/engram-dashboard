// The default rows for tabs, slots and settings, as loaded by the app's manifest: which command each key runs outside and inside a terminal, and
//   which keys a terminal keeps. Real key presses in WebView2 are not covered here.

import { afterEach, beforeAll, beforeEach, describe, expect, it, vi } from 'vitest'

vi.mock('@tauri-apps/api/core', () => ({ invoke: vi.fn(async () => undefined) }))
vi.mock('@tauri-apps/api/event', () => ({ listen: vi.fn(async () => vi.fn()) }))
vi.mock('@tauri-apps/api/window', () => ({ getCurrentWindow: () => ({ label: 'main' }) }))
vi.mock('../api/clientFactory', () => ({
  agentClient: new Proxy({}, { get: () => vi.fn(async () => undefined) }),
  getAgentClient: vi.fn(),
}))

import '../commands/contributions' // side-effect: every command and default row
import { handleKeydown, pauseKeybindings } from '../commands/keybindings'
import { getCommand, register, type Command, type CommandArgs } from '../commands/registry'

const COMMANDS = ['tab.create', 'tab.close', 'tab.next', 'tab.previous', 'tab.switchByIndex', 'slot.closeOrTab', 'slot.focusNext', 'slot.focusPrevious', 'slot.toggleExpand', 'window.zoomIn', 'window.zoomOut', 'window.zoomReset', 'window.toggleFullScreen', 'settings.open']
const ran = vi.fn<(id: string, args: CommandArgs | undefined) => void>()

beforeAll(() => {
  // The rows and the resolver are the subject; what each command does has its own test.
  const warn = vi.spyOn(console, 'warn').mockImplementation(() => {})
  for (const id of COMMANDS) {
    const { leaves: _leaves, ...cmd } = getCommand(id) as Command
    register({ ...cmd, run: args => ran(id, args) })
  }
  warn.mockRestore()
})

beforeEach(() => {
  ran.mockClear()
  document.body.innerHTML = `
    <div data-window-label="main"><button id="tabbar"></button></div>
    <div data-view-id="v1">
      <div class="engram-slot-frame" data-slot-id="s1"><div class="xterm"><textarea id="terminal"></textarea></div></div>
      <div class="engram-slot-frame" data-slot-id="s2"><div data-rich-live="1" data-agent-id="a1"><textarea id="chat"></textarea></div></div>
      <div class="engram-slot-frame" data-slot-id="s3"><div data-reference-graph><div id="graph" tabindex="0"></div></div></div>
    </div>
    <div data-engram-overlay="1"><input id="popup" /></div>`
})
afterEach(() => {
  document.body.innerHTML = ''
})

/** What the keyboard sends for the keys that are no letter or digit. */
const NAMED: Record<string, [key: string, code: string]> = {
  ',': [',', 'Comma'],
  '=': ['=', 'Equal'],
  '-': ['-', 'Minus'],
  f6: ['F6', 'F6'],
  f11: ['F11', 'F11'],
  enter: ['Enter', 'Enter'],
  tab: ['Tab', 'Tab'],
  'keypad plus': ['+', 'NumpadAdd'],
  'keypad minus': ['-', 'NumpadSubtract'],
  'keypad 0': ['0', 'Numpad0'],
  'keypad 0 without NumLock': ['Insert', 'Numpad0'],
}

/** Presses `key` (`ctrl+shift+w`) on the element `on`, or repeats it; `true` = the app took it. */
function press(key: string, on: string, repeat = false): boolean {
  const parts = key.split('+')
  const base = parts.pop()!
  const shift = parts.includes('shift')
  const [produced, code] = /^[a-z]$/.test(base)
    ? [shift ? base.toUpperCase() : base, `Key${base.toUpperCase()}`]
    : /^[0-9]$/.test(base)
      ? [base, `Digit${base}`]
      : [shift && base === '=' ? '+' : NAMED[base][0], NAMED[base][1]]
  const e = new KeyboardEvent('keydown', { key: produced, code, ctrlKey: parts.includes('ctrl'), shiftKey: shift, repeat, bubbles: true, cancelable: true })
  let taken = false
  const target = document.getElementById(on)!
  target.addEventListener('keydown', ev => (taken = handleKeydown(ev)), { once: true })
  target.dispatchEvent(e)
  expect(e.defaultPrevented).toBe(taken)
  return taken
}

const EVERYWHERE: [key: string, command: string, args: CommandArgs][] = [
  ['ctrl+tab', 'tab.next', {}],
  ['ctrl+shift+tab', 'tab.previous', {}],
  ...[1, 2, 3, 4, 5, 6, 7, 8].map((index): [string, string, CommandArgs] => [`ctrl+${index}`, 'tab.switchByIndex', { index }]),
  ['ctrl+9', 'tab.switchByIndex', { last: true }],
  ['ctrl+,', 'settings.open', {}],
  ['f6', 'slot.focusNext', {}],
  ['shift+f6', 'slot.focusPrevious', {}],
  ['ctrl+shift+enter', 'slot.toggleExpand', {}],
  ['ctrl+=', 'window.zoomIn', {}],
  ['ctrl+shift+=', 'window.zoomIn', {}],
  ['ctrl+keypad plus', 'window.zoomIn', {}],
  ['ctrl+-', 'window.zoomOut', {}],
  ['ctrl+keypad minus', 'window.zoomOut', {}],
  ['ctrl+0', 'window.zoomReset', {}],
  ['ctrl+keypad 0', 'window.zoomReset', {}],
  ['f11', 'window.toggleFullScreen', {}],
]

describe('default shortcuts', () => {
  it.each(['tabbar', 'chat', 'terminal', 'graph'])('focus in the %s: the keys that switch tabs and slots, the zoom keys, the full screen key and the settings key are the app\'s', on => {
    for (const [key, command, args] of EVERYWHERE) {
      ran.mockClear()
      expect(press(key, on), key).toBe(true)
      expect(ran.mock.calls, key).toEqual([[command, expect.objectContaining(args)]])
    }
  })

  it.each(['tabbar', 'chat'])('focus in the %s: Ctrl+T opens and Ctrl+W closes a tab; the terminal keys do nothing', on => {
    expect(press('ctrl+t', on)).toBe(true)
    expect(press('ctrl+w', on)).toBe(true)
    expect(ran.mock.calls.map(([id]) => id)).toEqual(['tab.create', 'tab.close'])
    expect(press('ctrl+shift+t', on)).toBe(false)
    expect(press('ctrl+shift+w', on)).toBe(false)
    expect(ran).toHaveBeenCalledTimes(2)
  })

  it('in a terminal Ctrl+T and Ctrl+W reach the program, and Ctrl+Shift+T opens a tab', () => {
    expect(press('ctrl+t', 'terminal')).toBe(false)
    expect(press('ctrl+w', 'terminal')).toBe(false)
    expect(ran).not.toHaveBeenCalled()
    expect(press('ctrl+shift+t', 'terminal')).toBe(true)
    expect(ran.mock.calls.map(([id]) => id)).toEqual(['tab.create'])
  })

  it.each([
    ['ctrl+t', 'chat', 'tab.create', 1],
    ['ctrl+w', 'chat', 'tab.close', 1],
    ['ctrl+shift+t', 'terminal', 'tab.create', 1],
    ['ctrl+shift+w', 'terminal', 'slot.closeOrTab', 1],
    ['ctrl+shift+enter', 'terminal', 'slot.toggleExpand', 1],
    ['ctrl+=', 'terminal', 'window.zoomIn', 1],
    ['ctrl+shift+=', 'chat', 'window.zoomIn', 1],
    ['ctrl+keypad plus', 'terminal', 'window.zoomIn', 1],
    ['ctrl+-', 'chat', 'window.zoomOut', 1],
    ['ctrl+0', 'terminal', 'window.zoomReset', 1],
    ['f11', 'terminal', 'window.toggleFullScreen', 1],
    ['ctrl+tab', 'terminal', 'tab.next', 3],
    ['ctrl+shift+tab', 'chat', 'tab.previous', 3],
    ['ctrl+2', 'terminal', 'tab.switchByIndex', 3],
    ['f6', 'terminal', 'slot.focusNext', 3],
    ['shift+f6', 'chat', 'slot.focusPrevious', 3],
  ])('held: %s in the %s runs %s %i time(s) for a press and two repeats, all taken', (key, on, command, times) => {
    expect([press(key, on), press(key, on, true), press(key, on, true)]).toEqual([true, true, true])
    expect(ran.mock.calls.map(([id]) => id)).toEqual(Array.from({ length: times }, () => command))
  })

  // ADR-0578: Ctrl+Shift+- is Ctrl+_ in a terminal (undo in a shell).
  it.each(['ctrl+keypad 0 without NumLock', 'ctrl+shift+-', '=', '-', '0'])('%s is not a zoom key', key => {
    expect(press(key, 'terminal')).toBe(false)
    expect(ran).not.toHaveBeenCalled()
  })

  // ADR-0580
  it('F11 also from an open popup', () => {
    expect(press('f11', 'popup')).toBe(true)
    expect(ran.mock.calls.map(([id]) => id)).toEqual(['window.toggleFullScreen'])
  })

  // ADR-0580
  it('under a dialog F11 is the only key of the app', () => {
    const release = pauseKeybindings()
    try {
      const taken = [...EVERYWHERE.map(([key]) => key), 'ctrl+t', 'ctrl+w'].filter(key => press(key, 'chat'))
      expect(taken).toEqual(['f11'])
      expect(ran.mock.calls.map(([id]) => id)).toEqual(['window.toggleFullScreen'])
    } finally {
      release()
    }
  })

  // ADR-0574
  it('Ctrl+Shift+Enter acts on the slot the keys are in', () => {
    expect(press('ctrl+shift+enter', 'chat')).toBe(true)
    expect(ran.mock.calls).toEqual([['slot.toggleExpand', { viewId: 'v1', slotId: 's2', agentId: 'a1' }]])
  })

  it("in a terminal Ctrl+Shift+W closes that terminal's slot (or tab)", () => {
    expect(press('ctrl+shift+w', 'terminal')).toBe(true)
    expect(ran.mock.calls).toEqual([['slot.closeOrTab', { viewId: 'v1', slotId: 's1' }]])
  })
})
