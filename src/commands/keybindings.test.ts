// The window's keymap listener (ADR-0505) — verified through the installed listener, not a pure predicate.

import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'

import type { KeybindingsClient, KeybindingsSnapshot } from '../api/keybindingsClient'
import { __resetKeyFailuresForTest, keyFailures } from '../keymap/keyFailures'
import { __resetDefaultKeybindingsForTest, registerDefaultKeybindings } from '../keymap/rows'
import { __resetRegistryForTest, register, type RunContext } from './registry'
import { installKeybindings, pauseKeybindings } from './keybindings'
import { useThemeStore } from '../store/themeStore'

/** A keybindings client whose snapshot the test sets. */
function fakeClient(initial: KeybindingsSnapshot | null = null) {
  let current = initial
  const listeners = new Set<(s: KeybindingsSnapshot) => void>()
  const client: KeybindingsClient = {
    snapshot: () => current,
    subscribe(l) {
      listeners.add(l)
      if (current) l(current)
      return () => listeners.delete(l)
    },
    write: () => Promise.reject(new Error('not in this test')),
    pull: () => Promise.reject(new Error('not in this test')),
    install: () => () => {},
  }
  return {
    client,
    set(s: KeybindingsSnapshot) {
      current = s
      for (const l of [...listeners]) l(s)
    },
  }
}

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

const install = (client = fakeClient().client) => {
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
    const d = installKeybindings(fakeClient().client)
    d()
    fire(document.body)
    expect(spy).not.toHaveBeenCalled()
  })

  it('StrictMode-style install→dispose→install → fires exactly once (no duplicate registration leak)', () => {
    const spy = vi.fn()
    register({ id: 'tab.next', title: () => 'next', run: spy })
    const d1 = installKeybindings(fakeClient().client)
    d1()
    install()
    fire(document.body)
    expect(spy).toHaveBeenCalledTimes(1)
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
    const f = fakeClient()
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
    const f = fakeClient()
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
