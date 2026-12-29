import { afterEach, describe, expect, it } from 'vitest'

import { classifyKeydown, noteKeydown, trackComposition, type CompositionFlag, type KeyEventLike } from './keyEvent'

function ev(over: Partial<KeyEventLike> & { altGraph?: boolean } = {}): KeyEventLike {
  const { altGraph = false, ...rest } = over
  return {
    key: 'a',
    code: 'KeyA',
    keyCode: 65,
    isComposing: false,
    ctrlKey: false,
    altKey: false,
    shiftKey: false,
    metaKey: false,
    getModifierState: k => k === 'AltGraph' && altGraph,
    ...rest,
  }
}

const closed = (): CompositionFlag => ({ open: false })

function candidates(e: KeyEventLike, flag: CompositionFlag = closed()): string[] | 'pass' {
  const v = classifyKeydown(e, flag)
  return v.kind === 'key' ? v.candidates : 'pass'
}

describe('classifyKeydown — candidates', () => {
  it('a Latin letter: the produced letter with the modifiers', () => {
    expect(candidates(ev({ key: 'T', code: 'KeyT', ctrlKey: true, shiftKey: true }))).toEqual(['ctrl+shift+t'])
  })

  it('a remapped Latin layout matches the produced letter only, not the physical one', () => {
    expect(candidates(ev({ key: 'f', code: 'KeyY', ctrlKey: true }))).toEqual(['ctrl+f'])
  })

  it('KeyY with Hangul ㅛ matches the physical letter (ctrl+shift+y in 한글 mode)', () => { // hangul-ok — the Korean IME case
    expect(candidates(ev({ key: 'ㅛ', code: 'KeyY', keyCode: 89, ctrlKey: true, shiftKey: true }))).toEqual(['ctrl+shift+y']) // hangul-ok
  })

  it('shift+1 comes from the physical code, not the produced "!"', () => {
    expect(candidates(ev({ key: '!', code: 'Digit1', keyCode: 49, shiftKey: true }))).toEqual(['shift+1'])
    expect(candidates(ev({ key: '+', code: 'Equal', keyCode: 187, shiftKey: true }))).toEqual(['shift+='])
  })

  it('named keys: Tab, Escape, arrows, space and F-keys', () => {
    expect(candidates(ev({ key: 'Tab', code: 'Tab', keyCode: 9, ctrlKey: true }))).toEqual(['ctrl+tab'])
    expect(candidates(ev({ key: 'Escape', code: 'Escape', keyCode: 27 }))).toEqual(['escape'])
    expect(candidates(ev({ key: 'ArrowUp', code: 'ArrowUp', keyCode: 38, shiftKey: true }))).toEqual(['shift+up'])
    expect(candidates(ev({ key: ' ', code: 'Space', keyCode: 32, ctrlKey: true }))).toEqual(['ctrl+space'])
    expect(candidates(ev({ key: 'F5', code: 'F5', keyCode: 116 }))).toEqual(['f5'])
  })

  it('a bare modifier does nothing', () => {
    for (const key of ['Control', 'Shift', 'Alt', 'Meta']) {
      expect(candidates(ev({ key, code: `${key}Left`, keyCode: 17, ctrlKey: key === 'Control' }))).toBe('pass')
    }
  })

  it('AltGr producing a symbol is text; AltGr producing a letter still matches', () => {
    expect(candidates(ev({ key: '@', code: 'KeyQ', ctrlKey: true, altKey: true, altGraph: true }))).toBe('pass')
    expect(candidates(ev({ key: 'q', code: 'KeyQ', ctrlKey: true, altKey: true, altGraph: true }))).toEqual(['ctrl+alt+q'])
  })

  it('keypad digits and signs with NumLock on give the grammar key; with NumLock off the named key', () => {
    expect(candidates(ev({ key: '1', code: 'Numpad1', keyCode: 97, ctrlKey: true }))).toEqual(['ctrl+1'])
    expect(candidates(ev({ key: '0', code: 'Numpad0', keyCode: 96 }))).toEqual(['0'])
    expect(candidates(ev({ key: '-', code: 'NumpadSubtract', keyCode: 109, ctrlKey: true }))).toEqual(['ctrl+-'])
    expect(candidates(ev({ key: '/', code: 'NumpadDivide', keyCode: 111, ctrlKey: true }))).toEqual(['ctrl+/'])
    expect(candidates(ev({ key: ',', code: 'NumpadDecimal', keyCode: 110, ctrlKey: true }))).toEqual(['ctrl+.'])
    expect(candidates(ev({ key: 'End', code: 'Numpad1', keyCode: 35 }))).toEqual(['end'])
    expect(candidates(ev({ key: 'Delete', code: 'NumpadDecimal', keyCode: 46 }))).toEqual(['delete'])
  })

  it('NumpadEqual and NumpadComma give = and , while they produce a character', () => {
    expect(candidates(ev({ key: '=', code: 'NumpadEqual', keyCode: 187, ctrlKey: true }))).toEqual(['ctrl+='])
    expect(candidates(ev({ key: ',', code: 'NumpadComma', keyCode: 194, ctrlKey: true }))).toEqual(['ctrl+,'])
  })

  it('Alt alone + keypad digits is Alt-code entry: no alt+<digit> candidate; other modifiers and keypad signs still match', () => {
    for (const d of ['0', '2', '3', '9']) {
      expect(candidates(ev({ key: d, code: `Numpad${d}`, keyCode: 96 + Number(d), altKey: true })), d).toBe('pass')
    }
    expect(candidates(ev({ key: '1', code: 'Numpad1', keyCode: 97, ctrlKey: true, altKey: true }))).toEqual(['ctrl+alt+1'])
    expect(candidates(ev({ key: '-', code: 'NumpadSubtract', keyCode: 109, altKey: true }))).toEqual(['alt+-'])
    expect(candidates(ev({ key: '1', code: 'Digit1', keyCode: 49, altKey: true }))).toEqual(['alt+1'])
  })

  it('a keyCode-229 keypad key gives no candidate (code alone cannot tell 1 from End)', () => {
    expect(candidates(ev({ key: 'Process', code: 'Numpad1', keyCode: 229, ctrlKey: true }))).toBe('pass')
    expect(candidates(ev({ key: 'Process', code: 'NumpadDecimal', keyCode: 229, ctrlKey: true }))).toBe('pass')
  })

  // ADR-0578
  it('NumpadAdd means the key that has +', () => {
    expect(candidates(ev({ key: '+', code: 'NumpadAdd', keyCode: 107, ctrlKey: true }))).toEqual(['ctrl+='])
    expect(candidates(ev({ key: '+', code: 'NumpadAdd', keyCode: 107, ctrlKey: true, shiftKey: true }))).toEqual(['ctrl+shift+='])
  })

  it('NumpadMultiply gives no candidate (the grammar has no spelling for *)', () => {
    expect(candidates(ev({ key: '*', code: 'NumpadMultiply', keyCode: 106, ctrlKey: true }))).toBe('pass')
  })

  it('IntlBackslash (the ISO key beside left Shift) means backslash', () => {
    expect(candidates(ev({ key: '<', code: 'IntlBackslash', keyCode: 226, ctrlKey: true }))).toEqual(['ctrl+\\'])
  })

  it('AltGr producing ² or ³ is text, not ctrl+alt+2/3', () => {
    expect(candidates(ev({ key: '²', code: 'Digit2', ctrlKey: true, altKey: true, altGraph: true }))).toBe('pass')
    expect(candidates(ev({ key: '³', code: 'Digit3', ctrlKey: true, altKey: true, altGraph: true }))).toBe('pass')
    expect(candidates(ev({ key: '2', code: 'Digit2', ctrlKey: true, altKey: true, altGraph: true }))).toEqual(['ctrl+alt+2'])
  })

  it('AltGr producing a non-ASCII decimal digit (Arabic-Indic ٢) reaches the physical digit', () => {
    expect(candidates(ev({ key: '٢', code: 'Digit2', ctrlKey: true, altKey: true, altGraph: true }))).toEqual(['ctrl+alt+2'])
  })

  it('AltGr Latin letters with accents (Polish ą ś ł ę) are text; a non-Latin letter still means its physical letter', () => {
    for (const [key, code] of [['ą', 'KeyA'], ['ś', 'KeyS'], ['ł', 'KeyL'], ['ę', 'KeyE']]) {
      expect(candidates(ev({ key, code, ctrlKey: true, altKey: true, altGraph: true })), key).toBe('pass')
    }
    expect(candidates(ev({ key: 'é', code: 'KeyE', ctrlKey: true }))).toBe('pass')
    expect(candidates(ev({ key: 'й', code: 'KeyQ', ctrlKey: true }))).toEqual(['ctrl+q'])
  })

  it('inherited object property names in key or code give no candidate', () => {
    expect(candidates(ev({ key: 'constructor', code: 'constructor' }))).toBe('pass')
    expect(candidates(ev({ key: 'toString', code: 'toString', keyCode: 229, ctrlKey: true }))).toBe('pass')
  })

  it('an unknown key gives no candidates', () => {
    expect(candidates(ev({ key: 'AudioVolumeUp', code: 'AudioVolumeUp', keyCode: 175 }))).toBe('pass')
  })
})

describe('classifyKeydown — IME rules in order', () => {
  it('rule 1: isComposing → text, even a chord', () => {
    expect(candidates(ev({ key: 'Process', code: 'KeyY', keyCode: 229, isComposing: true, ctrlKey: true }))).toBe('pass')
  })

  it('rule 1: the composition flag open → text, so a 229 Esc during composition stays text', () => {
    expect(candidates(ev({ key: 'Process', code: 'Escape', keyCode: 229 }), { open: true })).toBe('pass')
    // A chord is what the other rules would match — only the open flag keeps this one text.
    expect(candidates(ev({ key: 'Process', code: 'Enter', keyCode: 229, ctrlKey: true }), { open: true })).toBe('pass')
  })

  it('rule 2: an idle 229 Ctrl+Shift+KeyY fires as ctrl+shift+y', () => {
    expect(candidates(ev({ key: 'Process', code: 'KeyY', keyCode: 229, ctrlKey: true, shiftKey: true }))).toEqual(['ctrl+shift+y'])
  })

  // T-275, decision pending: the chat's Enter and Esc ignored every 229 before they became keymap rows.
  it('rule 3: a 229 non-character key (Escape, Enter, Tab, arrows, F-keys) with no composition open is text, Shift alone included; with Ctrl, Alt or Meta it is a chord', () => {
    for (const code of ['Escape', 'Enter', 'NumpadEnter', 'Tab', 'ArrowDown', 'F2']) {
      expect(candidates(ev({ key: 'Process', code, keyCode: 229 })), code).toBe('pass')
      expect(candidates(ev({ key: 'Process', code, keyCode: 229, shiftKey: true })), `shift+${code}`).toBe('pass')
    }
    expect(candidates(ev({ key: 'Process', code: 'Tab', keyCode: 229, ctrlKey: true }))).toEqual(['ctrl+tab'])
    expect(candidates(ev({ key: 'Process', code: 'Enter', keyCode: 229, altKey: true }))).toEqual(['alt+enter'])
    expect(candidates(ev({ key: 'Process', code: 'Enter', keyCode: 229, metaKey: true }))).toEqual(['meta+enter'])
  })

  it('rule 3: an unmodified 229 character key stays text (shift alone is not a chord)', () => {
    expect(candidates(ev({ key: 'Process', code: 'KeyY', keyCode: 229 }))).toBe('pass')
    expect(candidates(ev({ key: 'Process', code: 'KeyY', keyCode: 229, shiftKey: true }))).toBe('pass')
  })
})

describe('composition flag', () => {
  let dispose: (() => void) | null = null
  afterEach(() => {
    dispose?.()
    dispose = null
    document.body.innerHTML = ''
  })

  it('opens on compositionstart and closes on compositionend', () => {
    const flag = closed()
    dispose = trackComposition(window, flag)
    const input = document.body.appendChild(document.createElement('input'))
    input.dispatchEvent(new CompositionEvent('compositionstart', { bubbles: true }))
    expect(flag.open).toBe(true)
    input.dispatchEvent(new CompositionEvent('compositionend', { bubbles: true }))
    expect(flag.open).toBe(false)
  })

  it('a focus change closes it', () => {
    const flag = closed()
    dispose = trackComposition(window, flag)
    const input = document.body.appendChild(document.createElement('input'))
    const other = document.body.appendChild(document.createElement('button'))
    input.dispatchEvent(new CompositionEvent('compositionstart', { bubbles: true }))
    other.dispatchEvent(new FocusEvent('focusin', { bubbles: true }))
    expect(flag.open).toBe(false)
  })

  it('a plain keydown after the composing input unmounted mid-syllable closes it, and that key then matches', () => {
    const flag = closed()
    dispose = trackComposition(window, flag)
    const input = document.body.appendChild(document.createElement('input'))
    input.dispatchEvent(new CompositionEvent('compositionstart', { bubbles: true }))
    input.remove()
    expect(flag.open).toBe(true)
    const ctrlTab = ev({ key: 'Tab', code: 'Tab', keyCode: 9, ctrlKey: true })
    noteKeydown(flag, ctrlTab)
    expect(flag.open).toBe(false)
    expect(candidates(ctrlTab, flag)).toEqual(['ctrl+tab'])
  })

  it('a 229 or composing keydown leaves it open', () => {
    const flag: CompositionFlag = { open: true }
    noteKeydown(flag, { isComposing: false, keyCode: 229 })
    expect(flag.open).toBe(true)
    noteKeydown(flag, { isComposing: true, keyCode: 65 })
    expect(flag.open).toBe(true)
  })
})
