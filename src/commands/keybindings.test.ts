// The window's keymap listener (ADR-0505) — verified through the installed listener, not a pure predicate.

import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'

import type { KeybindingsSnapshot } from '../api/keybindingsClient'
import { fakeKeybindingsClient } from '../api/testing/fakeKeybindingsClient'
import { __resetKeyFailuresForTest, keyFailures } from '../keymap/keyFailures'
import { __resetDefaultKeybindingsForTest, registerDefaultKeybindings } from '../keymap/rows'
import { __resetRegistryForTest, register, type RunContext } from './registry'
import { commandOfKey, handleKeydown, heldKeyIsUnbound, installKeybindings, pauseKeybindings, takesWhileComposing } from './keybindings'
import { useThemeStore } from '../store/themeStore'

let dispose: (() => void) | null = null
const releases: (() => void)[] = []
const pause = () => {
  const release = pauseKeybindings()
  releases.push(release)
  return release
}

beforeEach(() => {
  __resetRegistryForTest()
  __resetDefaultKeybindingsForTest()
  __resetKeyFailuresForTest()
  registerDefaultKeybindings([{ key: 'ctrl+tab', area: 'global', command: 'tab.next' }])
})

afterEach(() => {
  dispose?.()
  dispose = null
  for (const release of releases.splice(0)) release()
  document.body.innerHTML = ''
  vi.restoreAllMocks()
})

function fire(target: EventTarget, init: KeyboardEventInit = { key: 'Tab', code: 'Tab', ctrlKey: true }): KeyboardEvent {
  const e = new KeyboardEvent('keydown', { bubbles: true, cancelable: true, ...init })
  target.dispatchEvent(e)
  return e
}

const install = (client = fakeKeybindingsClient().client) => {
  dispose = installKeybindings(client)
}

describe('installKeybindings (installed listener wiring/lifecycle)', () => {
  it('ctrl+tab on a non-edit target (document.body) → runs the bound command + preventDefault', () => {
    const spy = vi.fn()
    register({ id: 'tab.next', title: () => 'next', run: spy })
    install()
    const later = vi.fn()
    document.body.addEventListener('keydown', later)
    const e = fire(document.body)
    expect(spy).toHaveBeenCalledTimes(1)
    expect(e.defaultPrevented).toBe(true)
    expect(later).not.toHaveBeenCalled()
  })

  it('the wiring reaches the store action (document.body keydown)', () => {
    useThemeStore.getState().setTheme('dark')
    register({ id: 'tab.next', title: () => 'next', run: () => useThemeStore.getState().setTheme('light') })
    install()
    fire(document.body)
    expect(useThemeStore.getState().theme).toBe('light')
  })

  it('ctrl+tab now also switches tabs from a text input and a contenteditable (ADR-0505 decision 3)', () => {
    const spy = vi.fn()
    register({ id: 'tab.next', title: () => 'next', run: spy })
    install()
    const input = document.body.appendChild(document.createElement('input'))
    expect(fire(input).defaultPrevented).toBe(true)
    const editable = document.body.appendChild(document.createElement('div'))
    Object.defineProperty(editable, 'isContentEditable', { get: () => true })
    fire(editable)
    expect(spy).toHaveBeenCalledTimes(2)
  })

  it('does not run the command when the target is a .xterm descendant', () => {
    const spy = vi.fn()
    register({ id: 'tab.next', title: () => 'next', run: spy })
    install()
    const term = document.body.appendChild(document.createElement('div'))
    term.className = 'xterm'
    const helper = term.appendChild(document.createElement('textarea'))
    const e = fire(helper)
    expect(spy).not.toHaveBeenCalled()
    expect(e.defaultPrevented).toBe(false)
  })

  it('a composing keydown reaches the element', () => {
    const spy = vi.fn()
    register({ id: 'tab.next', title: () => 'next', run: spy })
    install()
    const e = fire(document.body, { key: 'Tab', code: 'Tab', ctrlKey: true, isComposing: true })
    expect(spy).not.toHaveBeenCalled()
    expect(e.defaultPrevented).toBe(false)
  })

  it('a composition left open by an unmounted input is cleared by the next plain keydown, which then fires', () => {
    const spy = vi.fn()
    register({ id: 'tab.next', title: () => 'next', run: spy })
    install()
    const input = document.body.appendChild(document.createElement('input'))
    input.dispatchEvent(new CompositionEvent('compositionstart', { bubbles: true }))
    input.remove()
    fire(document.body)
    expect(spy).toHaveBeenCalledTimes(1)
  })

  it('the run receives the human mark and the key context', () => {
    const spy = vi.fn<(args: unknown, ctx?: RunContext) => void>()
    register({ id: 'tab.next', title: () => 'next', run: spy })
    install()
    fire(document.body, { key: 'Tab', code: 'Tab', ctrlKey: true, repeat: true })
    const ctx = spy.mock.calls[0][1]
    expect(ctx?.human).toBe(true)
    expect(ctx?.key).toMatchObject({ key: 'ctrl+tab', area: 'global', repeat: true, target: document.body })
  })
})

describe('installKeybindings (installed listener wiring/lifecycle)', () => {
  it('does not fire while paused and does not preventDefault either', () => {
    const spy = vi.fn()
    register({ id: 'tab.next', title: () => 'next', run: spy })
    install()
    pause()
    const e = fire(document.body)
    expect(spy).not.toHaveBeenCalled()
    expect(e.defaultPrevented).toBe(false)
  })

  it('fires again when turned back on', () => {
    const spy = vi.fn()
    register({ id: 'tab.next', title: () => 'next', run: spy })
    install()
    const release = pause()
    fire(document.body)
    release()
    fire(document.body)
    expect(spy).toHaveBeenCalledTimes(1)
  })

  it('two overlapping pauses: the first released does not resume shortcuts under the second; a release twice counts once', () => {
    const spy = vi.fn()
    register({ id: 'tab.next', title: () => 'next', run: spy })
    install()
    const first = pause()
    const second = pause()
    first()
    first()
    fire(document.body)
    expect(spy).not.toHaveBeenCalled()
    second()
    fire(document.body)
    expect(spy).toHaveBeenCalledTimes(1)
  })
})

describe('installKeybindings (installed listener wiring/lifecycle)', () => {
  it('no longer fires after the disposer is called', () => {
    const spy = vi.fn()
    register({ id: 'tab.next', title: () => 'next', run: spy })
    const d = installKeybindings(fakeKeybindingsClient().client)
    d()
    fire(document.body)
    expect(spy).not.toHaveBeenCalled()
  })

  it('StrictMode-style install→dispose→install → fires exactly once (no duplicate registration leak)', () => {
    const spy = vi.fn()
    register({ id: 'tab.next', title: () => 'next', run: spy })
    const d1 = installKeybindings(fakeKeybindingsClient().client)
    d1()
    install()
    fire(document.body)
    expect(spy).toHaveBeenCalledTimes(1)
  })
})

describe('a held key (oncePerPress)', () => {
  const W: KeyboardEventInit = { key: 'w', code: 'KeyW', ctrlKey: true }
  const bind = (id: string, oncePerPress?: true) => {
    const spy = vi.fn()
    register({ id, title: () => id, oncePerPress, run: spy })
    return spy
  }

  it('a command that runs once per press takes the repeats of its key and runs nothing; a new press runs it again', () => {
    const spy = bind('once', true)
    registerDefaultKeybindings([{ key: 'ctrl+w', area: 'global', command: 'once' }])
    install()
    expect(fire(document.body, W).defaultPrevented).toBe(true)
    expect(fire(document.body, { ...W, repeat: true }).defaultPrevented).toBe(true)
    expect(fire(document.body, { ...W, repeat: true }).defaultPrevented).toBe(true)
    expect(spy).toHaveBeenCalledTimes(1)
    fire(document.body, W)
    expect(spy).toHaveBeenCalledTimes(2)
  })

  it("the same for a person's own key, and for a hold that began elsewhere", () => {
    const spy = bind('once', true)
    const f = fakeKeybindingsClient()
    install(f.client)
    f.set({ rev: 1, file: 'ok', bindings: [{ key: 'f7', command: 'once' }] })
    expect(fire(document.body, { key: 'F7', code: 'F7', repeat: true }).defaultPrevented).toBe(true)
    expect(spy).not.toHaveBeenCalled()
  })

  it('the repeats stay taken where the focus went meanwhile, though the key is unbound there; another key held there is not', () => {
    bind('once', true)
    registerDefaultKeybindings([
      { key: 'ctrl+w', area: 'global', command: 'once' },
      { key: 'ctrl+w', area: 'textInput', command: null },
    ])
    install()
    const input = document.body.appendChild(document.createElement('input'))
    fire(document.body, W)
    expect(fire(input, { ...W, repeat: true }).defaultPrevented).toBe(true)
    expect(fire(input, { key: 'x', code: 'KeyX', repeat: true }).defaultPrevented).toBe(false)
    expect(fire(input, W).defaultPrevented).toBe(false)
    expect(fire(input, { ...W, repeat: true }).defaultPrevented).toBe(false)
  })

  it('every other command runs on each repeat', () => {
    const spy = bind('tab.next')
    install()
    fire(document.body)
    fire(document.body, { key: 'Tab', code: 'Tab', ctrlKey: true, repeat: true })
    expect(spy).toHaveBeenCalledTimes(2)
  })
})

// ADR-0580
describe('a command that runs under a dialog (underModal)', () => {
  const F11: KeyboardEventInit = { key: 'F11', code: 'F11' }
  const setup = () => {
    const [allowed, other] = [vi.fn(), vi.fn()]
    register({ id: 'allowed', title: () => 'allowed', oncePerPress: true, underModal: true, run: allowed })
    register({ id: 'tab.next', title: () => 'next', run: other })
    registerDefaultKeybindings([{ key: 'f11', area: 'global', command: 'allowed' }])
    return { allowed, other }
  }

  it('runs once per press while paused, its repeats are taken, and no other key gets through', () => {
    const { allowed, other } = setup()
    install()
    pause()
    expect(fire(document.body, F11).defaultPrevented).toBe(true)
    expect(fire(document.body, { ...F11, repeat: true }).defaultPrevented).toBe(true)
    expect(allowed).toHaveBeenCalledTimes(1)
    expect(fire(document.body).defaultPrevented).toBe(false)
    expect(other).not.toHaveBeenCalled()
    fire(document.body, F11)
    expect(allowed).toHaveBeenCalledTimes(2)
  })

  it('a composing key, and a key an unbind row takes away, stay with the dialog', () => {
    const { allowed } = setup()
    const f = fakeKeybindingsClient()
    install(f.client)
    pause()
    expect(fire(document.body, { ...F11, isComposing: true }).defaultPrevented).toBe(false)
    f.set({ rev: 1, file: 'ok', bindings: [{ key: 'f11', command: null }] })
    expect(fire(document.body, F11).defaultPrevented).toBe(false)
    expect(allowed).not.toHaveBeenCalled()
  })

  it('the key held when the dialog came up goes to the dialog: its repeats are not taken', () => {
    const { allowed } = setup()
    register({ id: 'opens', title: () => 'opens', oncePerPress: true, run: () => void pause() })
    registerDefaultKeybindings([{ key: 'ctrl+w', area: 'global', command: 'opens' }])
    install()
    const W: KeyboardEventInit = { key: 'w', code: 'KeyW', ctrlKey: true }
    expect(fire(document.body, W).defaultPrevented).toBe(true)
    expect(fire(document.body, { ...W, repeat: true }).defaultPrevented).toBe(false)
    // Also where the dialog put the focus: a field of its own.
    expect(fire(document.body.appendChild(document.createElement('input')), { ...W, repeat: true }).defaultPrevented).toBe(false)
    expect(allowed).not.toHaveBeenCalled()
  })

  // ADR-0577 decision 2
  it.each([
    ['under the dialog', true],
    ['before it came up', false],
  ])('its key pressed %s and held: no repeat runs it or reaches the terminal, with the dialog open or gone', (_when, underDialog) => {
    const { allowed } = setup()
    install()
    const box = document.body.appendChild(document.createElement('div'))
    box.className = 'xterm'
    const input = box.appendChild(document.createElement('textarea'))
    const got: string[] = []
    input.addEventListener('keydown', e => {
      if (!handleKeydown(e)) got.push(e.key)
    })
    let release = underDialog ? pause() : null
    fire(document.body, F11)
    release ??= pause()
    fire(document.body.appendChild(document.createElement('input')), { ...F11, repeat: true })
    release()
    fire(input, { ...F11, repeat: true })
    expect(allowed).toHaveBeenCalledTimes(1)
    expect(got).toEqual([])
  })
})

// The focus goes on into a terminal or a text field while the key that sent it there is still down.
describe('a held key whose press was for something else', () => {
  const ENTER: KeyboardEventInit = { key: 'Enter', code: 'Enter' }
  const held = (init: KeyboardEventInit) => ({ ...init, repeat: true })
  const add = <K extends keyof HTMLElementTagNameMap>(tag: K, parent: Element = document.body) => parent.appendChild(document.createElement(tag))
  /** A terminal's input, whose keys come through the hook as in `TerminalSlot.tsx`; `got` = what its program receives. */
  function terminal() {
    const box = add('div')
    box.className = 'xterm'
    const input = add('textarea', box)
    const got: string[] = []
    input.addEventListener('keydown', e => {
      if (!handleKeydown(e)) got.push(e.key)
    })
    return { input, got }
  }

  it('pressed under a modal: its repeats go nowhere once the modal is gone, a new press does', () => {
    install()
    const { input, got } = terminal()
    const button = add('button')
    const release = pause()
    expect(fire(add('input'), ENTER).defaultPrevented).toBe(false)
    release()
    expect(fire(input, held(ENTER)).defaultPrevented).toBe(true)
    expect(fire(button, held(ENTER)).defaultPrevented).toBe(true)
    // A modifier pressed meanwhile starts no new press.
    fire(input, { key: 'Shift', code: 'ShiftLeft' })
    fire(input, held({ ...ENTER, shiftKey: true }))
    expect(got).toEqual(['Shift'])
    fire(input, { key: 'Enter', code: 'Enter', keyCode: 229 })
    expect(got).toEqual(['Shift', 'Enter'])
  })

  it('a release the window never saw: the next real press and its repeats count', () => {
    install()
    const { input, got } = terminal()
    const release = pause()
    fire(add('input'), ENTER)
    release()
    window.dispatchEvent(new Event('blur'))
    fire(input, ENTER)
    fire(input, held(ENTER))
    expect(got).toEqual(['Enter', 'Enter'])
  })

  it('under a modal every repeat reaches its element, as the press did', () => {
    install()
    const field = add('input')
    pause()
    for (const init of [ENTER, { key: 'a', code: 'KeyA' }]) {
      fire(field, init)
      expect(fire(field, held(init)).defaultPrevented).toBe(false)
    }
  })

  // S68 C29
  it('a held Esc goes on, as before', () => {
    install()
    const { input, got } = terminal()
    const release = pause()
    fire(add('input'), { key: 'Escape', code: 'Escape' })
    release()
    fire(input, held({ key: 'Escape', code: 'Escape' }))
    fire(add('button'), { key: 'Escape', code: 'Escape' })
    fire(input, held({ key: 'Escape', code: 'Escape' }))
    expect(got).toEqual(['Escape', 'Escape'])
  })

  it('pressed on a button, a field or nothing: a terminal or a text field gets none of its repeats', () => {
    install()
    const { input, got } = terminal()
    const field = add('input')
    for (const from of [add('button'), add('input'), document.body]) {
      fire(from, ENTER)
      expect(fire(input, held(ENTER)).defaultPrevented).toBe(true)
      expect(fire(field, held(ENTER)).defaultPrevented).toBe(true)
    }
    // An idle Korean IME can report a key as 229.
    expect(fire(input, held({ key: 'Process', code: 'Enter', keyCode: 229 })).defaultPrevented).toBe(true)
    expect(got).toEqual([])
  })

  it('held where it was pressed it repeats; Tab goes on through the fields', () => {
    install()
    const { input, got } = terminal()
    fire(input, { key: 'a', code: 'KeyA' })
    fire(input, held({ key: 'a', code: 'KeyA' }))
    expect(got).toEqual(['a', 'a'])
    const field = add('input')
    fire(field, { key: 'a', code: 'KeyA' })
    expect(fire(field, held({ key: 'a', code: 'KeyA' })).defaultPrevented).toBe(false)
    fire(field, { key: 'Tab', code: 'Tab' })
    expect(fire(add('input'), held({ key: 'Tab', code: 'Tab' })).defaultPrevented).toBe(false)
  })

  it('pressed in another window: a terminal gets none of its repeats', () => {
    install()
    const { input, got } = terminal()
    // The same key in the same terminal before: that press ended with the window's focus.
    fire(input, ENTER)
    window.dispatchEvent(new Event('blur'))
    fire(input, held(ENTER))
    fire(input, held(ENTER))
    expect(got).toEqual(['Enter'])
    fire(input, ENTER)
    fire(input, held(ENTER))
    expect(got).toEqual(['Enter', 'Enter', 'Enter'])
  })

  it('an element that loses the focus inside the window ends no press', () => {
    install()
    const from = add('input')
    fire(from, ENTER)
    from.dispatchEvent(new FocusEvent('blur'))
    // Not a terminal: that takes no repeat without its press either.
    expect(fire(add('input'), held(ENTER)).defaultPrevented).toBe(true)
  })

  // The Korean IME can send Enter again once it ended a syllable; not measured whether it is marked as a repeat then.
  it.each([
    ['229', { key: 'Process', code: 'Enter', keyCode: 229 }],
    ['229 without a code', { key: 'Process', code: '', keyCode: 229 }],
    ['isComposing', { ...ENTER, isComposing: true }],
  ])('an Enter that ended a syllable (%s), then a repeat of Enter on the same element: both the terminal and a command get it', (_how, composing) => {
    const send = vi.fn()
    register({ id: 'send', title: () => 'send', run: send })
    registerDefaultKeybindings([{ key: 'enter', area: 'textInput', command: 'send' }])
    install()
    const { input, got } = terminal()
    fire(input, composing)
    fire(input, held(ENTER))
    expect(got).toEqual([composing.key, 'Enter'])
    const field = add('input')
    fire(field, composing)
    fire(field, held(ENTER))
    expect(send).toHaveBeenCalledTimes(1)
  })

  it('a command the press did not run is not run by a repeat elsewhere; the one it ran goes on', () => {
    const send = vi.fn()
    const next = vi.fn()
    register({ id: 'send', title: () => 'send', run: send })
    register({ id: 'tab.next', title: () => 'next', run: next })
    registerDefaultKeybindings([{ key: 'enter', area: 'textInput', command: 'send' }])
    install()
    const field = add('input')
    fire(add('button'), ENTER)
    expect(fire(field, held(ENTER)).defaultPrevented).toBe(true)
    expect(send).not.toHaveBeenCalled()
    fire(field, ENTER)
    expect(send).toHaveBeenCalledTimes(1)
    fire(document.body)
    fire(terminal().input, { key: 'Tab', code: 'Tab', ctrlKey: true, repeat: true })
    expect(next).toHaveBeenCalledTimes(2)
  })
})

describe('installKeybindings — when gate', () => {
  it('a command bound with when:()=>false does not fire by key (FIX-5)', () => {
    const spy = vi.fn()
    register({ id: 'tab.next', title: () => 'next', when: () => false, run: spy })
    install()
    const e = fire(document.body)
    expect(spy).not.toHaveBeenCalled()
    expect(e.defaultPrevented).toBe(false)
  })

  it('ctrl+tab with tab.next unregistered falls through', () => {
    install()
    expect(fire(document.body).defaultPrevented).toBe(false)
  })

  it('a command bound with when:()=>true fires normally (FIX-5)', () => {
    const spy = vi.fn()
    register({ id: 'tab.next', title: () => 'next', when: () => true, run: spy })
    install()
    fire(document.body)
    expect(spy).toHaveBeenCalledTimes(1)
  })

  it('when `when` throws, the command does not run + it does not leak out of the listener + no preventDefault (FIX-B)', () => {
    const warn = vi.spyOn(console, 'warn').mockImplementation(() => {})
    const spy = vi.fn()
    register({
      id: 'tab.next',
      title: () => 'next',
      when: () => {
        throw new Error('ctx boom')
      },
      run: spy,
    })
    install()
    let e: KeyboardEvent | undefined
    expect(() => {
      e = fire(document.body)
    }).not.toThrow()
    expect(spy).not.toHaveBeenCalled()
    expect(e?.defaultPrevented).toBe(false)
    expect(warn).toHaveBeenCalled()
  })
})

describe('installKeybindings — user rows from the keybindings file', () => {
  it('a user unbind of ctrl+tab lets the key through; a user row binds another key', () => {
    const spy = vi.fn()
    register({ id: 'tab.next', title: () => 'next', run: spy })
    const f = fakeKeybindingsClient()
    install(f.client)
    f.set({ rev: 1, file: 'ok', bindings: [{ key: 'ctrl+tab', command: null }, { key: 'ctrl+shift+y', command: 'tab.next' }] })
    expect(fire(document.body).defaultPrevented).toBe(false)
    expect(spy).not.toHaveBeenCalled()
    fire(document.body, { key: 'Y', code: 'KeyY', ctrlKey: true, shiftKey: true })
    expect(spy).toHaveBeenCalledTimes(1)
  })

  it('rows with problems get one console warn line per applied snapshot', () => {
    const warn = vi.spyOn(console, 'warn').mockImplementation(() => {})
    register({ id: 'tab.next', title: () => 'next', run: () => {} })
    const f = fakeKeybindingsClient()
    install(f.client)
    const snap: KeybindingsSnapshot = { rev: 2, file: 'ok', bindings: [{ key: 'ctrl+k', command: 'gone' }] }
    f.set(snap)
    f.set(snap)
    expect(warn.mock.calls.filter(c => String(c[0]).startsWith('[keymap]'))).toHaveLength(1)
  })
})

// ADR-0584
describe('a key the browser answers itself', () => {
  it('keepsDefault: the command runs and the key goes no further, but its default stays', () => {
    const spy = vi.fn()
    register({ id: 'tab.next', title: () => 'next', keepsDefault: true, run: spy })
    install()
    const input = document.body.appendChild(document.createElement('input'))
    const reached = vi.fn()
    input.addEventListener('keydown', reached)
    expect(fire(input).defaultPrevented).toBe(false)
    expect(spy).toHaveBeenCalledTimes(1)
    expect(reached).not.toHaveBeenCalled()
  })

  it('heldKeyIsUnbound: from the press that met an unbind row, its repeats too, to the release or the next press', () => {
    register({ id: 'tab.next', title: () => 'next', run: () => {} })
    install(fakeKeybindingsClient({ rev: 1, file: 'ok', bindings: [{ key: 'ctrl+tab', command: null }] }).client)
    const k = { key: 'k', code: 'KeyK', ctrlKey: true }
    const tab = { key: 'Tab', code: 'Tab', ctrlKey: true }
    fire(document.body, k)
    expect(heldKeyIsUnbound()).toBe(false)
    fire(document.body)
    expect(heldKeyIsUnbound()).toBe(true)
    fire(document.body, { ...tab, repeat: true })
    expect(heldKeyIsUnbound()).toBe(true)
    document.body.dispatchEvent(new KeyboardEvent('keyup', { ...tab, bubbles: true }))
    expect(heldKeyIsUnbound()).toBe(false)
    fire(document.body)
    fire(document.body, k)
    expect(heldKeyIsUnbound()).toBe(false)
  })
})

describe('a command that runs while an IME composes (whileComposing)', () => {
  const V: KeyboardEventInit = { key: 'v', code: 'KeyV', keyCode: 86, ctrlKey: true, isComposing: true }
  beforeEach(() => registerDefaultKeybindings([{ key: 'ctrl+v', area: 'global', command: 'paste' }]))

  it('its key runs it; a command without the word, and a key the IME takes itself, are left to the IME', () => {
    const [paste, next] = [vi.fn(), vi.fn()]
    register({ id: 'paste', title: () => 'paste', whileComposing: true, run: paste })
    register({ id: 'tab.next', title: () => 'next', run: next })
    install()
    expect(fire(document.body, { ...V, key: 'Process', keyCode: 229 }).defaultPrevented).toBe(false)
    expect(fire(document.body, { key: 'Tab', code: 'Tab', keyCode: 9, ctrlKey: true, isComposing: true }).defaultPrevented).toBe(false)
    expect(fire(document.body, { key: 'Control', code: 'ControlLeft', keyCode: 17, ctrlKey: true, isComposing: true }).defaultPrevented).toBe(false)
    expect([paste, next].map(run => run.mock.calls.length)).toEqual([0, 0])
    expect(fire(document.body, V).defaultPrevented).toBe(true)
    expect(paste).toHaveBeenCalledTimes(1)
  })

  // The browser pastes on such a key by itself, and asks who may have it.
  it('its key is noted when it is unbound, and runs nothing; an unbound key of another command stays the IME\'s', () => {
    const paste = vi.fn()
    register({ id: 'paste', title: () => 'paste', whileComposing: true, run: paste })
    register({ id: 'tab.next', title: () => 'next', run: () => {} })
    install(fakeKeybindingsClient({ rev: 1, file: 'ok', bindings: [{ key: 'ctrl+v', command: null }, { key: 'ctrl+tab', command: null }] }).client)
    const press = (init: KeyboardEventInit) => {
      let taken = false
      document.body.addEventListener('keydown', e => (taken = takesWhileComposing(e)), { once: true })
      return [fire(document.body, init).defaultPrevented, taken, heldKeyIsUnbound()]
    }
    expect(press(V)).toEqual([false, true, true])
    expect(press({ key: 'Tab', code: 'Tab', keyCode: 9, ctrlKey: true, isComposing: true })).toEqual([false, false, false])
    expect(press({ ...V, key: 'Process', keyCode: 229 })).toEqual([false, false, false])
    expect(paste).not.toHaveBeenCalled()
  })

  it('a row above it that takes the key for a command without the word leaves the key to the IME as well', () => {
    const paste = vi.fn()
    register({ id: 'paste', title: () => 'paste', whileComposing: true, run: paste })
    register({ id: 'other', title: () => 'other', run: () => {} })
    registerDefaultKeybindings([{ key: 'ctrl+v', area: 'global', command: 'other' }])
    install()
    expect(fire(document.body, V).defaultPrevented).toBe(false)
    expect(paste).not.toHaveBeenCalled()
  })
})

describe('commandOfKey', () => {
  const keyOn = (target: Element, init: KeyboardEventInit) => {
    const e = new KeyboardEvent('keydown', { bubbles: true, cancelable: true, ...init })
    let command: string | null = null
    target.addEventListener('keydown', () => (command = commandOfKey(e)), { once: true })
    target.dispatchEvent(e)
    return { command, prevented: e.defaultPrevented }
  }

  // Only the rows are wanted: with the listener up the key would run its command.
  beforeEach(() => {
    install()
    dispose?.()
  })

  it('names the command a key stands for where it was pressed, runs nothing and takes no key', () => {
    const run = vi.fn()
    register({ id: 'tab.next', title: () => 'next', run })
    const field = document.body.appendChild(document.createElement('input'))
    expect(keyOn(field, { key: 'Tab', code: 'Tab', ctrlKey: true })).toEqual({ command: 'tab.next', prevented: false })
    expect(run).not.toHaveBeenCalled()
  })

  it('is null for a key that no row has, a modifier alone and a key of the IME', () => {
    register({ id: 'tab.next', title: () => 'next', run: () => {} })
    expect(keyOn(document.body, { key: 'k', code: 'KeyK' }).command).toBeNull()
    expect(keyOn(document.body, { key: 'Control', code: 'ControlLeft', ctrlKey: true }).command).toBeNull()
    expect(keyOn(document.body, { key: 'Tab', code: 'Tab', ctrlKey: true, isComposing: true }).command).toBeNull()
  })
})

describe('installKeybindings — key-run failure band', () => {
  it('a throwing command shows one band per key and command; a repeat updates it', async () => {
    vi.spyOn(console, 'warn').mockImplementation(() => {})
    let n = 0
    register({
      id: 'tab.next',
      title: () => 'Next tab',
      run: () => {
        throw new Error(`nope ${++n}`)
      },
    })
    install()
    fire(document.body)
    fire(document.body, { key: 'Tab', code: 'Tab', ctrlKey: true, repeat: true })
    expect(keyFailures()).toHaveLength(1)
    expect(keyFailures()[0]).toMatchObject({ key: 'Ctrl+Tab', commandId: 'tab.next', message: 'nope 2' })
  })
})
