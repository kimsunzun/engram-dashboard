// The window's keymap listener (ADR-0505) — verified through the installed listener, not a pure predicate.

import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'

import type { KeybindingsSnapshot } from '../api/keybindingsClient'
import { fakeKeybindingsClient } from '../api/testing/fakeKeybindingsClient'
import { __resetKeyFailuresForTest, keyFailures } from '../keymap/keyFailures'
import { __resetDefaultKeybindingsForTest, registerDefaultKeybindings } from '../keymap/rows'
import { __resetRegistryForTest, register, type RunContext } from './registry'
import { installKeybindings, pauseKeybindings } from './keybindings'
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
    expect(allowed).not.toHaveBeenCalled()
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
