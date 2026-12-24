// Key string grammar of the keymap (ADR-0505, ADR-0527): lowercase, `+`-joined, modifiers `ctrl` `alt` `shift` `meta` in that
//   order, then exactly one key. File rows, LLM arguments and default rows all pass through [`canonicalKey`]; the matcher
//   (`keyEvent.ts`) produces strings in the same form, so rows and events compare as plain strings.

/** Modifier names in their written order. */
export const MODIFIERS = ['ctrl', 'alt', 'shift', 'meta'] as const
export type Modifier = (typeof MODIFIERS)[number]

// Maps, not object literals: an object lookup would also find inherited names (`constructor+f2` read as a modifier).
const MODIFIER_ALIASES = new Map<string, Modifier>([
  ['ctrl', 'ctrl'],
  ['control', 'ctrl'],
  ['alt', 'alt'],
  ['shift', 'shift'],
  ['meta', 'meta'],
  ['win', 'meta'],
  ['cmd', 'meta'],
  ['super', 'meta'],
])

const KEY_ALIASES = new Map<string, string>([
  ['esc', 'escape'],
  ['return', 'enter'],
  ['arrowup', 'up'],
  ['arrowdown', 'down'],
  ['arrowleft', 'left'],
  ['arrowright', 'right'],
])

/** Unshifted punctuation keys of a US layout — a shifted symbol is written with its base key (`shift+1`, not `shift+!`). */
export const PUNCTUATION_KEYS = ['=', '-', '[', ']', '\\', ';', "'", ',', '.', '/', '`'] as const

const NAMED_KEYS = new Set<string>([
  'up',
  'down',
  'left',
  'right',
  'escape',
  'enter',
  'tab',
  'space',
  'backspace',
  'delete',
  'home',
  'end',
  'pageup',
  'pagedown',
  'insert',
  ...Array.from({ length: 24 }, (_, i) => `f${i + 1}`),
])

/** Whether `key` (already lowercase, aliases resolved) is a key name of the grammar. */
export function isKeyName(key: string): boolean {
  return /^[a-z0-9]$/.test(key) || (PUNCTUATION_KEYS as readonly string[]).includes(key) || NAMED_KEYS.has(key)
}

export type KeyParse =
  | { ok: true; key: string }
  /** `sequence` = the input holds a space, which v1 reserves for key sequences. */
  | { ok: false; reason: 'sequence' | 'malformed'; message: string }

/** The key grammar in words, for messages and help. */
export const KEY_FORM =
  'modifiers ctrl, alt, shift, meta joined by "+" and then one key (a letter, a digit, unshifted punctuation, or a named key such as escape, enter, tab, space, up, f1)'
export const KEY_EXAMPLE = 'e.g. "ctrl+shift+y", "escape", "shift+1"'

/** Input text longer than this many UTF-16 units is cut when it is quoted into a message. */
export const MAX_QUOTED = 64

/**
 * `text` as it goes into a message: cut to [`MAX_QUOTED`] (never between the halves of a surrogate pair), then JSON-quoted so
 * control characters are escaped; a cut text is followed by its full length in characters (code points). Used for every outside
 * text quoted into a keymap message — keys here, area and command values through `rows.ts` [`quoteValue`].
 */
export function quoteInput(text: string): string {
  if (text.length <= MAX_QUOTED) return JSON.stringify(text)
  const last = text.charCodeAt(MAX_QUOTED - 1)
  const end = last >= 0xd800 && last <= 0xdbff ? MAX_QUOTED - 1 : MAX_QUOTED
  let characters = 0
  for (const _ of text) characters++
  return `${JSON.stringify(text.slice(0, end))}… (${characters} characters)`
}

/**
 * The canonical spelling of a key string, or why it is refused. Any letter case and modifier order are accepted, as are the aliases
 * `esc`, `return`, `control`, `win`/`cmd`/`super` and `arrowup`…; a space anywhere is refused (sequences are not supported yet).
 */
export function canonicalKey(input: string): KeyParse {
  if (/\s/.test(input)) {
    return {
      ok: false,
      reason: 'sequence',
      message: `key sequences (keys separated by a space) are not supported yet — write one key with its modifiers, ${KEY_EXAMPLE}`,
    }
  }
  const lower = input.toLowerCase()
  const parts = lower.split('+')
  const keyPart = parts.pop() ?? ''
  const mods = new Set<Modifier>()
  for (const part of parts) {
    const mod = MODIFIER_ALIASES.get(part)
    if (mod === undefined || mods.has(mod)) return malformed(input)
    mods.add(mod)
  }
  const key = KEY_ALIASES.get(keyPart) ?? keyPart
  if (!isKeyName(key)) return malformed(input)
  return { ok: true, key: joinKey(mods, key) }
}

/** `mods` in the written order, then `key`. */
export function joinKey(mods: ReadonlySet<Modifier>, key: string): string {
  return [...MODIFIERS.filter(m => mods.has(m)), key].join('+')
}

function malformed(input: string): KeyParse {
  return {
    ok: false,
    reason: 'malformed',
    message: `malformed key ${quoteInput(input)} — ${KEY_FORM}; ${KEY_EXAMPLE}`,
  }
}
