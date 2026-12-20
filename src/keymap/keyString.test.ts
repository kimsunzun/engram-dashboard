import { describe, expect, it } from 'vitest'

import { canonicalKey } from './keyString'

const ok = (input: string) => {
  const r = canonicalKey(input)
  if (!r.ok) throw new Error(`expected ok for ${input}: ${r.message}`)
  return r.key
}

describe('canonicalKey — canonical form', () => {
  it('lowercases and orders modifiers ctrl, alt, shift, meta', () => {
    expect(ok('Shift+Ctrl+Y')).toBe('ctrl+shift+y')
    expect(ok('meta+alt+shift+ctrl+k')).toBe('ctrl+alt+shift+meta+k')
    expect(ok('ctrl+tab')).toBe('ctrl+tab')
  })

  it('accepts letters, digits, unshifted punctuation, named keys and f1–f24', () => {
    for (const k of ['a', '7', '=', '-', '[', ']', '\\', ';', "'", ',', '.', '/', '`', 'up', 'pagedown', 'insert', 'f1', 'f24', 'space']) {
      expect(ok(k)).toBe(k)
    }
  })

  it('resolves the aliases esc, return, control, win/cmd/super and arrow names', () => {
    expect(ok('Esc')).toBe('escape')
    expect(ok('return')).toBe('enter')
    expect(ok('Control+Tab')).toBe('ctrl+tab')
    expect(ok('win+e')).toBe('meta+e')
    expect(ok('cmd+e')).toBe('meta+e')
    expect(ok('super+e')).toBe('meta+e')
    expect(ok('ArrowUp')).toBe('up')
    expect(ok('shift+arrowleft')).toBe('shift+left')
  })
})

describe('canonicalKey — refusals', () => {
  it('a space is refused as a sequence, with a message saying sequences are not supported yet', () => {
    const r = canonicalKey('ctrl+k ctrl+s')
    expect(r.ok).toBe(false)
    if (r.ok) return
    expect(r.reason).toBe('sequence')
    expect(r.message).toContain('not supported yet')
  })

  it('refuses inherited object property names as modifiers or keys (constructor, __proto__, toString)', () => {
    for (const bad of ['constructor+f2', '__proto__+f2', 'toString+f2', 'hasOwnProperty+a', 'ctrl+constructor', 'valueOf']) {
      expect(canonicalKey(bad).ok, bad).toBe(false)
    }
  })

  it('refuses a shifted symbol, an unknown name, a bare modifier, a repeated modifier and an empty key', () => {
    for (const bad of ['shift+!', 'ctrl+hyper', 'ctrl', 'ctrl+ctrl+a', 'ctrl+', '', '+', 'f25', 'ab']) {
      const r = canonicalKey(bad)
      expect(r.ok, bad).toBe(false)
      if (!r.ok) expect(r.reason).toBe('malformed')
    }
  })
})
