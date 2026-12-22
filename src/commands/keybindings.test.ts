
import { afterEach, beforeEach, describe, expect, it, type Mock, vi } from 'vitest'

import { __resetRegistryForTest, register } from './registry'
import { FOCUS_SCOPE_ATTR, LIBRARY_SLOT_ATTR, PRESET_EDITOR_SCOPE } from './focusScope'
import {
  comboOf,
  installKeybindings,
  isEditableTarget,
  isMacPlatform,
  type KeyBinding,
  LIBRARY_COMMANDS,
  pauseKeybindings,
  PRESET_EDITOR_COMMANDS,
} from './keybindings'
import { useThemeStore } from '../store/themeStore'

// ─────────────────────────────────────────────────────────────────────────────
// ★jsdom does not implement HTMLElement.isContentEditable (always undefined)★ — browsers return the *effective* editability per the HTML spec; the production guard (isEditableTarget) treats isContentEditable as the authority (FIX-A), so leaning on jsdom's value would verify nothing of the contenteditable contract. Tests plant a spec-compliant getter (effective editability by walking up the contentEditable chain; plaintext-only/inheritance/"false" island boundaries per spec). Production code is untouched.
function withSpecContentEditable(el: HTMLElement): HTMLElement {
  Object.defineProperty(el, 'isContentEditable', {
    configurable: true,
    get(this: HTMLElement): boolean {
      let node: HTMLElement | null = this
      while (node) {
        const v = node.getAttribute?.('contenteditable')
        if (v != null) {
          const lc = v.toLowerCase()
          return lc === '' || lc === 'true' || lc === 'plaintext-only'
        }
        node = node.parentElement
      }
      return false
    },
  })
  return el
}

function mkCE(ce: string): HTMLElement {
  const el = document.createElement('div')
  el.setAttribute('contenteditable', ce)
  document.body.appendChild(el)
  return withSpecContentEditable(el)
}

afterEach(() => {
  document.body.innerHTML = ''
})

describe('isEditableTarget (ADR-0055 focus guard)', () => {
  it('<input> is an edit target → true', () => {
    const el = document.createElement('input')
    document.body.appendChild(el)
    expect(isEditableTarget(el)).toBe(true)
  })

  it('<textarea> is an edit target → true', () => {
    const el = document.createElement('textarea')
    document.body.appendChild(el)
    expect(isEditableTarget(el)).toBe(true)
  })

  it('<select> is an edit target → true', () => {
    const el = document.createElement('select')
    document.body.appendChild(el)
    expect(isEditableTarget(el)).toBe(true)
  })

  it('an element inside a contenteditable="true" ancestor → true', () => {
    const editable = mkCE('true')
    const inner = document.createElement('span')
    editable.appendChild(inner)
    withSpecContentEditable(inner)
    expect(isEditableTarget(inner)).toBe(true)
  })

  it('contenteditable="plaintext-only" → true (FIX-1: prevents a guard hole)', () => {
    const editable = mkCE('plaintext-only')
    expect(isEditableTarget(editable)).toBe(true)
  })

  it('an element inside a contenteditable="plaintext-only" ancestor → true', () => {
    const editable = mkCE('plaintext-only')
    const inner = document.createElement('span')
    editable.appendChild(inner)
    withSpecContentEditable(inner)
    expect(isEditableTarget(inner)).toBe(true)
  })

  it('contenteditable="false" → false (explicit non-edit allows shortcuts)', () => {
    const el = mkCE('false')
    expect(isEditableTarget(el)).toBe(false)
  })

  it('a contenteditable="false" island descendant inside an edit ancestor → false (FIX-A: the bug where closest crossed the boundary)', () => {
    const editable = mkCE('true')
    const island = document.createElement('button')
    island.setAttribute('contenteditable', 'false')
    const inner = document.createElement('span')
    island.appendChild(inner)
    editable.appendChild(island)
    withSpecContentEditable(island)
    withSpecContentEditable(inner)
    expect(isEditableTarget(inner)).toBe(false)
  })

  it('an element inside .xterm (terminal) → true (must not swallow terminal keys)', () => {
    const term = document.createElement('div')
    term.className = 'xterm'
    const row = document.createElement('div')
    term.appendChild(row)
    document.body.appendChild(term)
    expect(isEditableTarget(row)).toBe(true)
  })

  it('a plain <div> (non-edit) → false (shortcuts allowed)', () => {
    const el = document.createElement('div')
    document.body.appendChild(el)
    expect(isEditableTarget(el)).toBe(false)
  })

  it('null target → false (defence)', () => {
    expect(isEditableTarget(null)).toBe(false)
  })
})

describe('comboOf (key combination normalization)', () => {
  it('Ctrl+Shift+T → ctrl+shift+t (modifier order · lowercase normalization)', () => {
    const e = new KeyboardEvent('keydown', { key: 'T', ctrlKey: true, shiftKey: true })
    expect(comboOf(e)).toBe('ctrl+shift+t')
  })

  it('modifier keys themselves are excluded from the combo', () => {
    const e = new KeyboardEvent('keydown', { key: 'Control', ctrlKey: true })
    expect(comboOf(e)).toBe('ctrl')
  })

  it('a single key without modifiers → the key name only', () => {
    const e = new KeyboardEvent('keydown', { key: 'a' })
    expect(comboOf(e)).toBe('a')
  })
})

// ─────────────────────────────────────────────────────────────────────────────
// FIX-6: verify through the *actually installed listener*, not a pure predicate.
// ─────────────────────────────────────────────────────────────────────────────
describe('installKeybindings (installed listener wiring/lifecycle)', () => {
  let dispose: (() => void) | null = null
  /** Pauses a test took — released after it. */
  const releases: (() => void)[] = []
  const pause = () => {
    const release = pauseKeybindings()
    releases.push(release)
    return release
  }

  beforeEach(() => {
    __resetRegistryForTest()
    // Each test registers its own command, so it depends on the side-effect import of no adapter module.
  })

  afterEach(() => {
    dispose?.()
    dispose = null
    for (const release of releases.splice(0)) release()
    document.body.innerHTML = ''
    vi.restoreAllMocks()
  })

  function fireCtrlTab(target: EventTarget): KeyboardEvent {
    const e = new KeyboardEvent('keydown', {
      key: 'Tab',
      ctrlKey: true,
      bubbles: true,
      cancelable: true,
    })
    target.dispatchEvent(e)
    return e
  }

  it('ctrl+tab on a non-edit target (document.body) → runs the bound command + preventDefault', () => {
    const spy = vi.fn()
    // Swap the default binding (ctrl+tab → tab.next) for this test's spy command.
    register({ id: 'tab.next', title: () => 'next', run: spy })
    dispose = installKeybindings()

    const e = fireCtrlTab(document.body)
    expect(spy).toHaveBeenCalledTimes(1)
    expect(e.defaultPrevented).toBe(true)
  })

  it('the wiring reaches the store action (document.body keydown)', () => {
    // ★Do not run the real adapter★ — adapters register as a module side effect and are not re-registered after `__resetRegistryForTest()` if another test already cache-imported them (test-order dependence); register directly here and check only that "key → run → store action" connects.
    // ★themeStore is chosen because it is a **store observable without Tauri**★ — `tab.next`'s store (viewStore) goes through invoke, so measuring it would measure a mock, not the wiring.
    useThemeStore.getState().setTheme('dark')
    const THEMES = ['dark', 'light', 'e-ink'] as const
    register({
      id: 'tab.next',
      title: () => 'next',
      run: () => {
        const cur = useThemeStore.getState().theme
        const next = THEMES[(THEMES.indexOf(cur) + 1) % THEMES.length]
        useThemeStore.getState().setTheme(next)
      },
    })
    dispose = installKeybindings()
    fireCtrlTab(document.body)
    expect(useThemeStore.getState().theme).toBe('light')
  })

  it('does not run the command when the target is an <input> (the guard is wired into the listener)', () => {
    const spy = vi.fn()
    register({ id: 'tab.next', title: () => 'next', run: spy })
    dispose = installKeybindings()

    const input = document.createElement('input')
    document.body.appendChild(input)
    const e = fireCtrlTab(input)
    expect(spy).not.toHaveBeenCalled()
    expect(e.defaultPrevented).toBe(false)
  })

  it('does not run the command when the target is a .xterm descendant', () => {
    const spy = vi.fn()
    register({ id: 'tab.next', title: () => 'next', run: spy })
    dispose = installKeybindings()

    const term = document.createElement('div')
    term.className = 'xterm'
    const row = document.createElement('div')
    term.appendChild(row)
    document.body.appendChild(term)
    fireCtrlTab(row)
    expect(spy).not.toHaveBeenCalled()
  })

  it('does not run the command when the target is contenteditable="plaintext-only"', () => {
    const spy = vi.fn()
    register({ id: 'tab.next', title: () => 'next', run: spy })
    dispose = installKeybindings()

    const editable = document.createElement('div')
    editable.setAttribute('contenteditable', 'plaintext-only')
    document.body.appendChild(editable)
    withSpecContentEditable(editable)
    fireCtrlTab(editable)
    expect(spy).not.toHaveBeenCalled()
  })

  // ── Stops while the restore modal is up (TRD S21-storage §6-7 N4) ──
  it('does not fire while paused and does not preventDefault either', () => {
    const spy = vi.fn()
    register({ id: 'tab.next', title: () => 'next', run: spy })
    dispose = installKeybindings()

    pause()
    const e = fireCtrlTab(document.body)
    expect(spy).not.toHaveBeenCalled()
    expect(e.defaultPrevented).toBe(false)
  })

  it('fires again when turned back on', () => {
    const spy = vi.fn()
    register({ id: 'tab.next', title: () => 'next', run: spy })
    dispose = installKeybindings()

    const release = pause()
    fireCtrlTab(document.body)
    release()
    fireCtrlTab(document.body)
    expect(spy).toHaveBeenCalledTimes(1)
  })

  it('two overlapping pauses: the first released does not resume shortcuts under the second; a release twice counts once', () => {
    const spy = vi.fn()
    register({ id: 'tab.next', title: () => 'next', run: spy })
    dispose = installKeybindings()

    const first = pause()
    const second = pause()
    first()
    first()
    fireCtrlTab(document.body)
    expect(spy).not.toHaveBeenCalled()
    second()
    fireCtrlTab(document.body)
    expect(spy).toHaveBeenCalledTimes(1)
  })

  it('no longer fires after the disposer is called', () => {
    const spy = vi.fn()
    register({ id: 'tab.next', title: () => 'next', run: spy })
    const d = installKeybindings()
    d()
    fireCtrlTab(document.body)
    expect(spy).not.toHaveBeenCalled()
  })

  it('StrictMode-style install→dispose→install → fires exactly once (no duplicate registration leak)', () => {
    const spy = vi.fn()
    register({ id: 'tab.next', title: () => 'next', run: spy })
    const d1 = installKeybindings()
    d1()
    dispose = installKeybindings()
    fireCtrlTab(document.body)
    expect(spy).toHaveBeenCalledTimes(1)
  })

  it('a command bound with when:()=>false does not fire by key (FIX-5)', () => {
    const spy = vi.fn()
    register({ id: 'tab.next', title: () => 'next', when: () => false, run: spy })
    dispose = installKeybindings()

    const e = fireCtrlTab(document.body)
    expect(spy).not.toHaveBeenCalled()
    expect(e.defaultPrevented).toBe(false)
  })

  it('a command bound with when:()=>true fires normally (FIX-5)', () => {
    const spy = vi.fn()
    register({ id: 'tab.next', title: () => 'next', when: () => true, run: spy })
    dispose = installKeybindings()

    const e = fireCtrlTab(document.body)
    expect(spy).toHaveBeenCalledTimes(1)
    expect(e.defaultPrevented).toBe(true)
  })

  it('when `when` throws, the command does not run + it does not leak out of the listener + no preventDefault (FIX-B)', () => {
    const spy = vi.fn()
    register({
      id: 'tab.next',
      title: () => 'next',
      when: () => {
        throw new Error('x')
      },
      run: spy,
    })
    dispose = installKeybindings()

    // dispatchEvent returns normally if no throw leaks out of the listener (no uncaught outside the handler).
    const e = fireCtrlTab(document.body)
    expect(spy).not.toHaveBeenCalled()
    expect(e.defaultPrevented).toBe(false)
  })
})

// ─────────────────────────────────────────────────────────────────────────────
// Rows sharing a combination, per-OS keys, and fall-through when no row takes the key.
// ─────────────────────────────────────────────────────────────────────────────
function press(target: EventTarget, init: KeyboardEventInit): KeyboardEvent {
  const e = new KeyboardEvent('keydown', { bubbles: true, cancelable: true, ...init })
  target.dispatchEvent(e)
  return e
}

describe('installKeybindings (several rows per combination)', () => {
  let dispose: (() => void) | null = null

  beforeEach(() => {
    __resetRegistryForTest()
  })

  afterEach(() => {
    dispose?.()
    dispose = null
    document.body.innerHTML = ''
  })

  function twoRows(firstWhen: () => boolean, secondWhen: () => boolean): KeyBinding[] {
    return [
      { win: 'escape', mac: 'escape', command: 'first.cmd', when: firstWhen },
      { win: 'escape', mac: 'escape', command: 'second.cmd', when: secondWhen },
    ]
  }

  it('the first row whose when holds takes the key; the later row does not run', () => {
    const first = vi.fn()
    const second = vi.fn()
    register({ id: 'first.cmd', title: () => 'first', run: first })
    register({ id: 'second.cmd', title: () => 'second', run: second })
    dispose = installKeybindings(twoRows(() => true, () => true), false)

    const e = press(document.body, { key: 'Escape' })
    expect(first).toHaveBeenCalledTimes(1)
    expect(second).not.toHaveBeenCalled()
    expect(e.defaultPrevented).toBe(true)
  })

  it('a row whose when is false is passed over and the next row takes the key', () => {
    const first = vi.fn()
    const second = vi.fn()
    register({ id: 'first.cmd', title: () => 'first', run: first })
    register({ id: 'second.cmd', title: () => 'second', run: second })
    dispose = installKeybindings(twoRows(() => false, () => true), false)

    press(document.body, { key: 'Escape' })
    expect(first).not.toHaveBeenCalled()
    expect(second).toHaveBeenCalledTimes(1)
  })

  it('a row whose when throws is passed over like a false one', () => {
    const second = vi.fn()
    register({ id: 'first.cmd', title: () => 'first', run: vi.fn() })
    register({ id: 'second.cmd', title: () => 'second', run: second })
    const rows = twoRows(
      () => {
        throw new Error('x')
      },
      () => true,
    )
    dispose = installKeybindings(rows, false)

    press(document.body, { key: 'Escape' })
    expect(second).toHaveBeenCalledTimes(1)
  })

  it('a row whose command is unregistered is passed over and the next row takes the key', () => {
    const second = vi.fn()
    register({ id: 'second.cmd', title: () => 'second', run: second })
    dispose = installKeybindings(twoRows(() => true, () => true), false)

    const e = press(document.body, { key: 'Escape' })
    expect(second).toHaveBeenCalledTimes(1)
    expect(e.defaultPrevented).toBe(true)
  })

  it("a row whose command's own when is false is passed over and the next row takes the key", () => {
    const first = vi.fn()
    const second = vi.fn()
    register({ id: 'first.cmd', title: () => 'first', when: () => false, run: first })
    register({ id: 'second.cmd', title: () => 'second', run: second })
    dispose = installKeybindings(twoRows(() => true, () => true), false)

    press(document.body, { key: 'Escape' })
    expect(first).not.toHaveBeenCalled()
    expect(second).toHaveBeenCalledTimes(1)
  })

  it('in a text field only a row marked beforeEditableGuard is taken; the unmarked row of the same key is passed over', () => {
    const marked = vi.fn()
    const plain = vi.fn()
    register({ id: 'first.cmd', title: () => 'first', run: plain })
    register({ id: 'second.cmd', title: () => 'second', run: marked })
    dispose = installKeybindings(
      [
        { win: 'f5', mac: 'f5', command: 'first.cmd' },
        { win: 'f5', mac: 'f5', command: 'second.cmd', beforeEditableGuard: true },
      ],
      false,
    )
    const input = document.createElement('input')
    document.body.appendChild(input)
    expect(press(input, { key: 'F5' }).defaultPrevented).toBe(true)
    expect(marked).toHaveBeenCalledTimes(1)
    expect(plain).not.toHaveBeenCalled()
    press(document.body, { key: 'F5' })
    expect(plain).toHaveBeenCalledTimes(1)
  })

  it('no row taking the key → nothing runs and no preventDefault (the key falls through)', () => {
    const first = vi.fn()
    register({ id: 'first.cmd', title: () => 'first', run: first })
    // first.cmd's row is gated off and second.cmd is not registered.
    dispose = installKeybindings(twoRows(() => false, () => true), false)

    const e = press(document.body, { key: 'Escape' })
    expect(first).not.toHaveBeenCalled()
    expect(e.defaultPrevented).toBe(false)
  })
})

describe('installKeybindings (Windows and Mac keys)', () => {
  let dispose: (() => void) | null = null
  const table: KeyBinding[] = [
    { win: 'ctrl+z', mac: 'meta+z', command: 'undo.cmd' },
    { win: 'ctrl+y', mac: null, command: 'redo.cmd' },
    { win: null, mac: 'meta+k', command: 'mac.only' },
    // Written out of comboOf's modifier order on purpose.
    { win: 'shift+ctrl+x', mac: 'meta+shift+x', command: 'cut.cmd' },
  ]
  const spies: Record<string, Mock<() => void>> = {}

  beforeEach(() => {
    __resetRegistryForTest()
    for (const id of ['undo.cmd', 'redo.cmd', 'mac.only', 'cut.cmd']) {
      spies[id] = vi.fn()
      register({ id, title: () => id, run: spies[id] })
    }
  })

  afterEach(() => {
    dispose?.()
    dispose = null
  })

  it('not Mac: the win keys fire, the mac keys do not', () => {
    dispose = installKeybindings(table, false)
    press(document.body, { key: 'z', ctrlKey: true })
    press(document.body, { key: 'y', ctrlKey: true })
    expect(spies['undo.cmd']).toHaveBeenCalledTimes(1)
    expect(spies['redo.cmd']).toHaveBeenCalledTimes(1)

    const metaZ = press(document.body, { key: 'z', metaKey: true })
    const metaK = press(document.body, { key: 'k', metaKey: true })
    expect(spies['undo.cmd']).toHaveBeenCalledTimes(1)
    expect(spies['mac.only']).not.toHaveBeenCalled()
    expect(metaZ.defaultPrevented).toBe(false)
    expect(metaK.defaultPrevented).toBe(false)
  })

  it('Mac: the mac keys fire, the win keys and a null mac key do not', () => {
    dispose = installKeybindings(table, true)
    press(document.body, { key: 'z', metaKey: true })
    press(document.body, { key: 'k', metaKey: true })
    expect(spies['undo.cmd']).toHaveBeenCalledTimes(1)
    expect(spies['mac.only']).toHaveBeenCalledTimes(1)

    const ctrlZ = press(document.body, { key: 'z', ctrlKey: true })
    const ctrlY = press(document.body, { key: 'y', ctrlKey: true })
    expect(spies['undo.cmd']).toHaveBeenCalledTimes(1)
    expect(spies['redo.cmd']).not.toHaveBeenCalled()
    expect(ctrlZ.defaultPrevented).toBe(false)
    expect(ctrlY.defaultPrevented).toBe(false)
  })

  it('a row written in another modifier order still matches the pressed combination', () => {
    dispose = installKeybindings(table, false)
    press(document.body, { key: 'X', ctrlKey: true, shiftKey: true })
    dispose()
    dispose = installKeybindings(table, true)
    press(document.body, { key: 'x', metaKey: true, shiftKey: true })
    expect(spies['cut.cmd']).toHaveBeenCalledTimes(2)
  })
})

describe('isMacPlatform', () => {
  afterEach(() => {
    vi.restoreAllMocks()
  })

  it('MacIntel → true; Win32 → false', () => {
    const platform = vi.spyOn(navigator, 'platform', 'get')
    platform.mockReturnValue('MacIntel')
    expect(isMacPlatform()).toBe(true)
    platform.mockReturnValue('Win32')
    expect(isMacPlatform()).toBe(false)
  })
})

describe('installKeybindings (S25 preset editor rows of the real table)', () => {
  let dispose: (() => void) | null = null
  const spies: Record<string, Mock<() => void>> = {}

  beforeEach(() => {
    __resetRegistryForTest()
  })

  afterEach(() => {
    dispose?.()
    dispose = null
    document.body.innerHTML = ''
  })

  function registerEditorCommands(): void {
    for (const id of Object.values(PRESET_EDITOR_COMMANDS)) {
      spies[id] = vi.fn()
      register({ id, title: () => id, run: spies[id] })
    }
  }

  function scopeRoot(): HTMLElement {
    const root = document.createElement('div')
    root.setAttribute(FOCUS_SCOPE_ATTR, PRESET_EDITOR_SCOPE)
    document.body.appendChild(root)
    return root
  }

  function focusedButtonIn(parent: HTMLElement): HTMLButtonElement {
    const button = document.createElement('button')
    parent.appendChild(button)
    button.focus()
    return button
  }

  const WIN_KEYS: [string, KeyboardEventInit, string][] = [
    ['Esc', { key: 'Escape' }, PRESET_EDITOR_COMMANDS.closeCard],
    ['Ctrl+Z', { key: 'z', ctrlKey: true }, PRESET_EDITOR_COMMANDS.undo],
    ['Ctrl+Shift+Z', { key: 'Z', ctrlKey: true, shiftKey: true }, PRESET_EDITOR_COMMANDS.redo],
    ['Ctrl+Y', { key: 'y', ctrlKey: true }, PRESET_EDITOR_COMMANDS.redo],
    ['Ctrl+S', { key: 's', ctrlKey: true }, PRESET_EDITOR_COMMANDS.save],
  ]

  it.each(WIN_KEYS)('%s with the commands unregistered, focus in the editor → falls through', (_name, init) => {
    const button = focusedButtonIn(scopeRoot())
    dispose = installKeybindings(undefined, false)
    expect(press(button, init).defaultPrevented).toBe(false)
  })

  it.each(WIN_KEYS)('%s with the commands registered, focus outside the editor → falls through', (_name, init) => {
    registerEditorCommands()
    scopeRoot()
    const outside = focusedButtonIn(document.body)
    dispose = installKeybindings(undefined, false)
    expect(press(outside, init).defaultPrevented).toBe(false)
    for (const spy of Object.values(spies)) expect(spy).not.toHaveBeenCalled()
  })

  it.each(WIN_KEYS)('%s with the commands registered, focus in the editor → runs its command + preventDefault', (_name, init, id) => {
    registerEditorCommands()
    const button = focusedButtonIn(scopeRoot())
    dispose = installKeybindings(undefined, false)
    expect(press(button, init).defaultPrevented).toBe(true)
    expect(spies[id]).toHaveBeenCalledTimes(1)
  })

  it('Esc with focus in the portal card (a second marked element) closes the card', () => {
    registerEditorCommands()
    scopeRoot()
    const cardButton = focusedButtonIn(scopeRoot())
    dispose = installKeybindings(undefined, false)
    press(cardButton, { key: 'Escape' })
    expect(spies[PRESET_EDITOR_COMMANDS.closeCard]).toHaveBeenCalledTimes(1)
  })

  it('Ctrl+Z in a text field inside the editor falls through to the field (focus guard)', () => {
    registerEditorCommands()
    const input = document.createElement('input')
    scopeRoot().appendChild(input)
    input.focus()
    dispose = installKeybindings(undefined, false)
    expect(press(input, { key: 'z', ctrlKey: true }).defaultPrevented).toBe(false)
    expect(spies[PRESET_EDITOR_COMMANDS.undo]).not.toHaveBeenCalled()
  })

  it('Esc in a terminal inside the editor scope falls through to the terminal (PRD SD15)', () => {
    registerEditorCommands()
    const term = document.createElement('div')
    term.className = 'xterm'
    scopeRoot().appendChild(term)
    const textarea = document.createElement('div')
    textarea.tabIndex = 0
    term.appendChild(textarea)
    textarea.focus()
    dispose = installKeybindings(undefined, false)
    expect(press(textarea, { key: 'Escape' }).defaultPrevented).toBe(false)
    expect(spies[PRESET_EDITOR_COMMANDS.closeCard]).not.toHaveBeenCalled()
  })

  it('Mac: Cmd+Z · Cmd+Shift+Z · Cmd+S run undo · redo · save; Ctrl+Y is unbound', () => {
    registerEditorCommands()
    const button = focusedButtonIn(scopeRoot())
    dispose = installKeybindings(undefined, true)
    press(button, { key: 'z', metaKey: true })
    press(button, { key: 'z', metaKey: true, shiftKey: true })
    press(button, { key: 's', metaKey: true })
    const ctrlY = press(button, { key: 'y', ctrlKey: true })
    expect(spies[PRESET_EDITOR_COMMANDS.undo]).toHaveBeenCalledTimes(1)
    expect(spies[PRESET_EDITOR_COMMANDS.redo]).toHaveBeenCalledTimes(1)
    expect(spies[PRESET_EDITOR_COMMANDS.save]).toHaveBeenCalledTimes(1)
    expect(ctrlY.defaultPrevented).toBe(false)
  })

  it('ctrl+tab with tab.next unregistered falls through', () => {
    dispose = installKeybindings(undefined, false)
    expect(press(document.body, { key: 'Tab', ctrlKey: true }).defaultPrevented).toBe(false)
  })
})

describe('installKeybindings (S25 library rows of the real table)', () => {
  let dispose: (() => void) | null = null
  const spies: Record<string, Mock<() => void>> = {}

  beforeEach(() => {
    __resetRegistryForTest()
    for (const id of Object.values(LIBRARY_COMMANDS)) {
      spies[id] = vi.fn()
      register({ id, title: () => id, run: spies[id] })
    }
  })

  afterEach(() => {
    dispose?.()
    dispose = null
    document.body.innerHTML = ''
  })

  function focusedButtonInLibrary(): HTMLButtonElement {
    const root = document.createElement('div')
    root.setAttribute(LIBRARY_SLOT_ATTR, '2')
    const button = document.createElement('button')
    root.appendChild(button)
    document.body.appendChild(root)
    button.focus()
    return button
  }

  it('Alt+← / Alt+→ with the focus in a library slot run back / forward and stop the webview history (preventDefault)', () => {
    const button = focusedButtonInLibrary()
    dispose = installKeybindings(undefined, false)
    expect(press(button, { key: 'ArrowLeft', altKey: true }).defaultPrevented).toBe(true)
    expect(press(button, { key: 'ArrowRight', altKey: true }).defaultPrevented).toBe(true)
    expect(spies[LIBRARY_COMMANDS.back]).toHaveBeenCalledTimes(1)
    expect(spies[LIBRARY_COMMANDS.forward]).toHaveBeenCalledTimes(1)
  })

  it('Alt+← with the focus outside every library slot falls through', () => {
    const outside = document.createElement('button')
    document.body.appendChild(outside)
    outside.focus()
    dispose = installKeybindings(undefined, false)
    expect(press(outside, { key: 'ArrowLeft', altKey: true }).defaultPrevented).toBe(false)
    expect(spies[LIBRARY_COMMANDS.back]).not.toHaveBeenCalled()
  })

  it('Alt+← in the search field of a library slot falls through to the field (focus guard)', () => {
    const input = document.createElement('input')
    focusedButtonInLibrary().parentElement!.appendChild(input)
    input.focus()
    dispose = installKeybindings(undefined, false)
    expect(press(input, { key: 'ArrowLeft', altKey: true }).defaultPrevented).toBe(false)
    expect(spies[LIBRARY_COMMANDS.back]).not.toHaveBeenCalled()
  })

  it('F5 / Ctrl+F with the focus in a library slot run refresh / find and stop the webview reload and find', () => {
    const button = focusedButtonInLibrary()
    dispose = installKeybindings(undefined, false)
    expect(press(button, { key: 'F5' }).defaultPrevented).toBe(true)
    expect(press(button, { key: 'f', ctrlKey: true }).defaultPrevented).toBe(true)
    expect(spies[LIBRARY_COMMANDS.refresh]).toHaveBeenCalledTimes(1)
    expect(spies[LIBRARY_COMMANDS.find]).toHaveBeenCalledTimes(1)
  })

  it('F5 / Ctrl+F in a text field of a library slot are still taken (beforeEditableGuard); Alt+← there is not', () => {
    const input = document.createElement('input')
    focusedButtonInLibrary().parentElement!.appendChild(input)
    input.focus()
    dispose = installKeybindings(undefined, false)
    expect(press(input, { key: 'F5' }).defaultPrevented).toBe(true)
    expect(press(input, { key: 'f', ctrlKey: true }).defaultPrevented).toBe(true)
    expect(press(input, { key: 'ArrowLeft', altKey: true }).defaultPrevented).toBe(false)
    expect(spies[LIBRARY_COMMANDS.refresh]).toHaveBeenCalledTimes(1)
    expect(spies[LIBRARY_COMMANDS.find]).toHaveBeenCalledTimes(1)
    expect(spies[LIBRARY_COMMANDS.back]).not.toHaveBeenCalled()
  })

  it('F5 outside every library slot falls through (the webview reloads as before)', () => {
    const outside = document.createElement('button')
    document.body.appendChild(outside)
    outside.focus()
    dispose = installKeybindings(undefined, false)
    expect(press(outside, { key: 'F5' }).defaultPrevented).toBe(false)
    expect(spies[LIBRARY_COMMANDS.refresh]).not.toHaveBeenCalled()
  })

  it('Mac: Cmd+R / Cmd+F run refresh / find', () => {
    const button = focusedButtonInLibrary()
    dispose = installKeybindings(undefined, true)
    press(button, { key: 'r', metaKey: true })
    press(button, { key: 'f', metaKey: true })
    expect(spies[LIBRARY_COMMANDS.refresh]).toHaveBeenCalledTimes(1)
    expect(spies[LIBRARY_COMMANDS.find]).toHaveBeenCalledTimes(1)
  })

  it('Mac: Cmd+[ / Cmd+] run back / forward; Alt+← does not', () => {
    const button = focusedButtonInLibrary()
    dispose = installKeybindings(undefined, true)
    press(button, { key: '[', metaKey: true })
    press(button, { key: ']', metaKey: true })
    expect(press(button, { key: 'ArrowLeft', altKey: true }).defaultPrevented).toBe(false)
    expect(spies[LIBRARY_COMMANDS.back]).toHaveBeenCalledTimes(1)
    expect(spies[LIBRARY_COMMANDS.forward]).toHaveBeenCalledTimes(1)
  })
})
