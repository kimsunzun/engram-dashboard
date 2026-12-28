// pcName (the PC name rule the PC connection tab checks before sending) — the cases of the daemon's `names_follow_the_rules` test, the
//   byte limit counted in UTF-8, the daemon's trim, and the promise to trusted.rs (read the launcherWiring.test.ts way): `check_name`
//   and `is_invisible` must equal the reviewed copies below, so any edit there fails here until pcName.ts is reviewed against it; then
//   `MAX_NAME_BYTES` and the ranges must equal this side's, and this side's classes must refuse exactly what Rust's do.
import { describe, expect, it } from 'vitest'

import { INVISIBLE, MAX_NAME_BYTES, pcNameError, phoneNameError } from './pcName'

// Only this file uses Node standard modules — a file-scope ambient declaration (the `src/store/chatStyleStore.test.ts` way).
declare function require(id: string): {
  readFileSync(path: string, enc: string): string
  join(...parts: string[]): string
}
declare const process: { cwd(): string }

const { readFileSync } = require('node:fs')
const { join } = require('node:path')

const TRUSTED_RS = 'crates/engram-dashboard-daemon/src/link/peer/trusted.rs'

/** The lines of the Rust function `name` in trusted.rs, trimmed, blank lines dropped — from its signature to its closing brace. */
function rustFn(source: string, name: string): string[] {
  const start = source.indexOf(`fn ${name}(`)
  if (start < 0) throw new Error(`fn ${name} not found in ${TRUSTED_RS}`)
  const rest = source.slice(start)
  const end = rest.search(/\r?\n}\r?\n/)
  if (end < 0) throw new Error(`the end of fn ${name} not found in ${TRUSTED_RS}`)
  return rest
    .slice(0, end + rest.slice(end).indexOf('}') + 1)
    .split(/\r?\n/)
    .map(line => line.trim())
    .filter(line => line !== '')
}

// The reviewed copies (trimmed lines) of the two functions pcName.ts mirrors. When trusted.rs changes them, review pcName.ts against the
//   change first, then copy the new lines here.
const CHECK_NAME = [
  'fn check_name(name: &str) -> Result<(), String> {',
  'if name.is_empty() {',
  'return Err("a PC name is required".to_string());',
  '}',
  'if name.len() > MAX_NAME_BYTES {',
  'return Err(format!("a PC name is at most {MAX_NAME_BYTES} bytes"));',
  '}',
  'if name.contains(\'@\')',
  '|| name',
  '.chars()',
  '.any(|c| c.is_whitespace() || c.is_control() || is_invisible(c))',
  '{',
  'return Err(',
  '"a PC name has no \'@\', spaces, control or invisible formatting characters".to_string(),',
  ');',
  '}',
  'Ok(())',
  '}',
]
const CHECK_PHONE_NAME = [
  'fn check_phone_name(name: &str) -> Result<(), String> {',
  'if name.is_empty() {',
  'return Err("a phone name is required".to_string());',
  '}',
  "if name.starts_with(' ') || name.ends_with(' ') {",
  'return Err("a phone name does not start or end with a space".to_string());',
  '}',
  'if name.len() > MAX_NAME_BYTES {',
  'return Err(format!("a phone name is at most {MAX_NAME_BYTES} bytes"));',
  '}',
  "check_name(&name.replace(' ', \"\")).map_err(|_| {",
  '"a phone name has no \'@\', no white space but plain spaces, and no control or invisible formatting characters".to_string()',
  '})',
  '}',
]
const IS_INVISIBLE = [
  'fn is_invisible(c: char) -> bool {',
  'const INVISIBLE: &[(u32, u32)] = &[',
  '(0x00AD, 0x00AD),',
  '(0x034F, 0x034F),',
  '(0x0600, 0x0605),',
  '(0x061C, 0x061C),',
  '(0x06DD, 0x06DD),',
  '(0x070F, 0x070F),',
  '(0x0890, 0x0891),',
  '(0x08E2, 0x08E2),',
  '(0x115F, 0x1160),',
  '(0x17B4, 0x17B5),',
  '(0x180B, 0x180F),',
  '(0x200B, 0x200F),',
  '(0x202A, 0x202E),',
  '(0x2060, 0x206F),',
  '(0x3164, 0x3164),',
  '(0xFE00, 0xFE0F),',
  '(0xFEFF, 0xFEFF),',
  '(0xFFA0, 0xFFA0),',
  '(0xFFF0, 0xFFFB),',
  '(0x110BD, 0x110BD),',
  '(0x110CD, 0x110CD),',
  '(0x13430, 0x1343F),',
  '(0x1BCA0, 0x1BCA3),',
  '(0x1D173, 0x1D17A),',
  '(0xE0000, 0xE0FFF),',
  '];',
  'let c = c as u32;',
  'INVISIBLE.iter().any(|&(lo, hi)| (lo..=hi).contains(&c))',
  '}',
]

// What Rust's `char::is_whitespace` (White_Space) and `char::is_control` (Cc) answer true for — printed by this toolchain's std over all
//   of Unicode (2026-12-17); both properties are stable, so a fixed list stands in for running Rust here.
const RUST_WHITESPACE = new Set([0x09, 0x0a, 0x0b, 0x0c, 0x0d, 0x20, 0x85, 0xa0, 0x1680, ...range(0x2000, 0x200a), 0x2028, 0x2029, 0x202f, 0x205f, 0x3000])
const RUST_CONTROL = new Set([...range(0x00, 0x1f), ...range(0x7f, 0x9f)])

function range(lo: number, hi: number): number[] {
  return Array.from({ length: hi - lo + 1 }, (_, i) => lo + i)
}

describe('pcNameError', () => {
  it('takes names of any script, up to the byte limit', () => {
    expect(pcNameError('office-pc')).toBeNull()
    expect(pcNameError('n'.repeat(MAX_NAME_BYTES))).toBeNull()
    // A Korean name, written as escapes (source text stays free of Hangul).
    expect(pcNameError('\uC0AC\uBB34\uC2E4-pc')).toBeNull()
  })

  it("an empty name is the field's to read, not a refusal", () => {
    expect(pcNameError('')).toBeNull()
  })

  it('counts the limit in UTF-8 bytes, as the daemon does — not in UTF-16 units or characters', () => {
    // A Hangul syllable is 3 bytes in UTF-8 and 1 UTF-16 unit.
    const syllables = Math.floor(MAX_NAME_BYTES / 3)
    expect(pcNameError('\uC0AC'.repeat(syllables))).toBeNull()
    expect(pcNameError('\uC0AC'.repeat(syllables + 1))).toBe('pcLink.nameTooLong')
    expect(pcNameError('n'.repeat(MAX_NAME_BYTES + 1))).toBe('pcLink.nameTooLong')
  })

  it.each([
    ['an @', 'a@b'],
    ['a space', 'a b'],
    ['a tab', 'a\tb'],
    ['a control character (BEL)', 'a\u0007b'],
    ['a no-break space', 'a\u00A0b'],
    ['an ideographic space', 'a\u3000b'],
    ['a zero-width space', 'home\u200B'],
    ['a right-to-left override', '\u202Eemoh'],
    ['a soft hyphen', 'ho\u00ADme'],
    ['a byte order mark', 'home\uFEFF'],
    ['a tag character', 'home\u{E0041}'],
    ['a variation selector', 'home\uFE0F'],
    ['a supplementary variation selector', 'home\u{E0100}'],
    ['a combining grapheme joiner', 'ho\u034Fme'],
    ['the Hangul filler', '\u3164'],
    ['a Hangul jungseong filler', 'home\u1160'],
    ['the halfwidth Hangul filler', 'ho\uFFA0me'],
    ['a Mongolian free variation selector', 'home\u180B'],
  ])('refuses a name with %s', (_name, name) => {
    expect(pcNameError(name)).toBe('pcLink.nameCharacters')
  })

  it('reads the name as the daemon does after Rust str::trim — U+0085 at either end is trimmed, not refused', () => {
    expect(pcNameError('\u0085office')).toBeNull()
    expect(pcNameError('office\u0085')).toBeNull()
    expect(pcNameError(' \u0085office\u2028')).toBeNull()
    // The daemon trims to nothing and refuses it as empty.
    expect(pcNameError('\u0085')).toBe('pcLink.nameCharacters')
    // U+FEFF is not White_Space: the daemon keeps it and refuses it as invisible.
    expect(pcNameError('\uFEFFoffice')).toBe('pcLink.nameCharacters')
    expect(pcNameError('\u0085\uFEFFoffice')).toBe('pcLink.nameCharacters')
    // The limit counts what is left after the trim.
    expect(pcNameError(`\u0085${'n'.repeat(MAX_NAME_BYTES)}\u0085`)).toBeNull()
  })

  it('refuses a pasted name of 64,000 spaces between two letters quickly — the trim does not rescan the inner run', () => {
    // Measures real latency on purpose: a quadratic trim took about 5 s on this input; the bound is loose against a slow machine.
    const name = `a${' '.repeat(64_000)}b`
    const start = performance.now()
    expect(pcNameError(name)).toBe('pcLink.nameTooLong')
    expect(pcNameError(' '.repeat(64_000))).toBe('pcLink.nameCharacters')
    expect(performance.now() - start).toBeLessThan(250)
  })

  it('a name both too long and with a refused character is refused for its length, as check_name checks the length first', () => {
    expect(pcNameError('@'.repeat(MAX_NAME_BYTES + 1))).toBe('pcLink.nameTooLong')
  })
})

describe('phoneNameError', () => {
  it('takes plain spaces between the words, and refuses the rest of what a PC name may not have', () => {
    expect(phoneNameError('Galaxy S24')).toBeNull()
    expect(phoneNameError('')).toBeNull()
    // A no-break space and a zero-width space.
    expect(phoneNameError(`a${String.fromCodePoint(0xa0)}b`)).toBe('phones.nameCharacters')
    expect(phoneNameError(`home${String.fromCodePoint(0x200b)}`)).toBe('phones.nameCharacters')
    expect(phoneNameError('me@home')).toBe('phones.nameCharacters')
  })

  it('counts the spaces in the limit, as the daemon does', () => {
    expect(phoneNameError(`a${' '.repeat(MAX_NAME_BYTES - 2)}b`)).toBeNull()
    expect(phoneNameError(`a${' '.repeat(MAX_NAME_BYTES - 1)}b`)).toBe('pcLink.nameTooLong')
  })
})

describe('the promise to trusted.rs', () => {
  const source = readFileSync(join(process.cwd(), TRUSTED_RS), 'utf8')

  it('check_name and is_invisible are the reviewed copies', () => {
    expect(rustFn(source, 'check_name')).toEqual(CHECK_NAME)
    expect(rustFn(source, 'is_invisible')).toEqual(IS_INVISIBLE)
    expect(rustFn(source, 'check_phone_name')).toEqual(CHECK_PHONE_NAME)
  })

  it('MAX_NAME_BYTES is the daemon constant', () => {
    const rust = /pub\(crate\) const MAX_NAME_BYTES: usize = ([\d_]+);/.exec(source)
    expect(rust, `MAX_NAME_BYTES not found in ${TRUSTED_RS}`).not.toBeNull()
    expect(MAX_NAME_BYTES).toBe(Number(rust![1].replace(/_/g, '')))
  })

  /** The ranges of the Rust `is_invisible` table, as trusted.rs writes them. */
  const rustRanges = () =>
    [...rustFn(source, 'is_invisible').join('\n').matchAll(/\(0x([0-9A-Fa-f_]+),\s*0x([0-9A-Fa-f_]+)\)/g)].map(m => [
      parseInt(m[1].replace(/_/g, ''), 16),
      parseInt(m[2].replace(/_/g, ''), 16),
    ])

  it('INVISIBLE holds the ranges of is_invisible', () => {
    const ranges = rustRanges()
    expect(ranges.length).toBeGreaterThan(0)
    expect(INVISIBLE.map(r => [...r])).toEqual(ranges)
  })

  it('refuses inside a name exactly what check_name does: @, Rust whitespace, Rust control and invisible — every BMP code point and every invisible range', () => {
    // Judged by the Rust table read from trusted.rs, not by INVISIBLE — so a validator that skips a range fails here too.
    const ranges = rustRanges()
    const invisible = (cp: number) => ranges.some(([lo, hi]) => cp >= lo && cp <= hi)
    const wrong: string[] = []
    // The edges named first, then the whole BMP without the surrogates.
    const points = [0x80, 0x84, 0x85, 0x86, 0x9f, 0xa0, 0x1c, 0x1f, 0x2028, 0x2029, 0x180e, 0x200b, 0xfeff, ...range(0, 0xd7ff), ...range(0xe000, 0xffff)]
    // Every invisible range with its neighbours, the supplementary ones too.
    const edges = ranges.flatMap(([lo, hi]) => range(lo - 1, hi + 1))
    for (const cp of [...points, ...edges]) {
      const rust = cp === 0x40 || RUST_WHITESPACE.has(cp) || RUST_CONTROL.has(cp) || invisible(cp)
      const ts = pcNameError(`a${String.fromCodePoint(cp)}b`) === 'pcLink.nameCharacters'
      if (rust !== ts) wrong.push(cp.toString(16))
    }
    expect(wrong).toEqual([])
  })
})
