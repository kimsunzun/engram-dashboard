import { describe, expect, it } from 'vitest'

import { canonicalKey, KEY_EXAMPLE, KEY_FORM, quoteInput } from './keyString'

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

describe('quoteInput and the malformed message', () => {
  it('a malformed key quotes the input cut and escaped, then the form and an example', () => {
    const long = canonicalKey(`ctrl+${'x'.repeat(100_000)}`)
    if (long.ok) throw new Error('expected a refusal')
    expect(long.message).toBe(`malformed key "ctrl+${'x'.repeat(59)}"… (100005 characters) — ${KEY_FORM}; ${KEY_EXAMPLE}`)
    const controlKey = `ctrl+${String.fromCharCode(1)}`
    const control = canonicalKey(controlKey)
    if (control.ok) throw new Error('expected a refusal')
    expect(control.message).toContain(`malformed key ${JSON.stringify(controlKey)} — `)
    expect(control.message).not.toContain(String.fromCharCode(1))
  })

  it('quotes short text whole and cuts long text before quoting, never inside a surrogate pair, counting code points', () => {
    expect(quoteInput('a"b')).toBe(JSON.stringify('a"b'))
    const emoji = String.fromCodePoint(0x1f600)
    expect(quoteInput(`${'a'.repeat(63)}${emoji}b`)).toBe(`"${'a'.repeat(63)}"… (65 characters)`)
    expect(quoteInput(emoji.repeat(40))).toBe(`"${emoji.repeat(32)}"… (40 characters)`)
    expect(quoteInput('\n'.repeat(100))).toBe(`${JSON.stringify('\n'.repeat(64))}… (100 characters)`)
  })
})
