// One keydown → what the keymap may match (ADR-0505): steps 2–5 of the matching order — IME composition, a bare modifier, AltGr,
//   then the key candidates. Step 1 (the Modal pause) is the entry point's (`commands/keybindings.ts`), which also owns the
//   window's composition flag and keeps it current with [`trackComposition`] and [`noteKeydown`].
// Candidates follow t3code's rule (`apps/web/src/keybindings.ts` `shortcutKeyFromEvent` / `resolveEventKeys`): the produced letter
//   when it is a–z, else the physical code's character for digits and punctuation, else the named key, and the physical letter
//   too when the produced character is a non-Latin letter — so `ctrl+shift+y` matches in Hangul mode and a remapped Latin layout
//   never matches two letters at once.

import { joinKey, type Modifier } from './keyString'

/** The fields of a `KeyboardEvent` the matcher reads — a DOM `KeyboardEvent` fits as is. */
export interface KeyEventLike {
  key: string
  code: string
  keyCode: number
  isComposing: boolean
  ctrlKey: boolean
  altKey: boolean
  shiftKey: boolean
  metaKey: boolean
  getModifierState(key: string): boolean
}

/** The window's composition flag — open between `compositionstart` and its end (see [`trackComposition`]). */
export interface CompositionFlag {
  open: boolean
}

export type KeyVerdict =
  /** Not for the keymap — the key reaches the element as input (composition, AltGr text, a bare modifier, an unknown key). */
  | { kind: 'pass' }
  /** Canonical key strings to look up, most specific first. */
  | { kind: 'key'; candidates: string[] }

/** keyCode the browser reports for a key the IME is handling (MDN keydown_event "Ignoring keydown during IME composition"). */
const IME_KEYCODE = 229

const BARE_MODIFIER_KEYS = new Set(['Control', 'Shift', 'Alt', 'Meta', 'AltGraph', 'OS'])

// Lookup tables are Maps: an object lookup would also find inherited names (`constructor`, `toString`).

/** Physical codes of the main block's punctuation → the grammar's unshifted character (`IntlBackslash` = the ISO key beside left Shift). */
const CODE_CHARACTERS = new Map<string, string>([
  ['Minus', '-'],
  ['Equal', '='],
  ['BracketLeft', '['],
  ['BracketRight', ']'],
  ['Backslash', '\\'],
  ['IntlBackslash', '\\'],
  ['Semicolon', ';'],
  ['Quote', "'"],
  ['Comma', ','],
  ['Period', '.'],
  ['Slash', '/'],
  ['Backquote', '`'],
])

/**
 * Keypad codes → the grammar key they mean while they produce a character (NumLock on). `NumpadAdd` and `NumpadMultiply` are absent:
 * the grammar has no spelling for `+` (the joiner) or `*` (a shifted symbol), so they give no candidate.
 */
const NUMPAD_CHARACTERS = new Map<string, string>([
  ...Array.from({ length: 10 }, (_, i): [string, string] => [`Numpad${i}`, String(i)]),
  ['NumpadSubtract', '-'],
  ['NumpadDivide', '/'],
  ['NumpadDecimal', '.'],
  ['NumpadEqual', '='],
  ['NumpadComma', ','],
])

const NAMED_BY_KEY = new Map<string, string>([
  ['Escape', 'escape'],
  ['Esc', 'escape'],
  ['Enter', 'enter'],
  ['Tab', 'tab'],
  [' ', 'space'],
  ['Spacebar', 'space'],
  ['Backspace', 'backspace'],
  ['Delete', 'delete'],
  ['Home', 'home'],
  ['End', 'end'],
  ['PageUp', 'pageup'],
  ['PageDown', 'pagedown'],
  ['Insert', 'insert'],
  ['ArrowUp', 'up'],
  ['ArrowDown', 'down'],
  ['ArrowLeft', 'left'],
  ['ArrowRight', 'right'],
])

const NAMED_BY_CODE = new Map<string, string>([
  ['Escape', 'escape'],
  ['Enter', 'enter'],
  ['NumpadEnter', 'enter'],
  ['Tab', 'tab'],
  ['Space', 'space'],
  ['Backspace', 'backspace'],
  ['Delete', 'delete'],
  ['Home', 'home'],
  ['End', 'end'],
  ['PageUp', 'pageup'],
  ['PageDown', 'pagedown'],
  ['Insert', 'insert'],
  ['ArrowUp', 'up'],
  ['ArrowDown', 'down'],
  ['ArrowLeft', 'left'],
  ['ArrowRight', 'right'],
])

/** A single letter of a script other than Latin (Hangul ㅛ, Cyrillic й) — its keydown also means the physical letter. (hangul-ok) */
function isNonLatinLetter(produced: string): boolean {
  return [...produced].length === 1 && /^\p{L}$/u.test(produced) && !/^\p{Script=Latin}$/u.test(produced)
}

/** Codes of the non-character keys IME rule 3 matches from `code`: Escape, Enter, Tab, the arrows and the F-keys. */
function isNonCharacterCode(code: string): boolean {
  return (
    code === 'Escape' ||
    code === 'Enter' ||
    code === 'NumpadEnter' ||
    code === 'Tab' ||
    code.startsWith('Arrow') ||
    /^F([1-9]|1[0-9]|2[0-4])$/.test(code)
  )
}

function functionKey(name: string): string | undefined {
  const m = /^F([1-9]|1[0-9]|2[0-4])$/.exec(name)
  return m ? `f${m[1]}` : undefined
}

/** The physical key's name from `code` alone — letters, digits, punctuation and named keys. */
function keyFromCode(code: string): string | undefined {
  const letter = /^Key([A-Z])$/.exec(code)
  if (letter) return letter[1].toLowerCase()
  const digit = /^Digit([0-9])$/.exec(code)
  if (digit) return digit[1]
  // No keypad codes here: `code` alone cannot tell Numpad1 meaning 1 from Numpad1 meaning End (NumLock off), so they give no candidate.
  return CODE_CHARACTERS.get(code) ?? NAMED_BY_CODE.get(code) ?? functionKey(code)
}

/** The base keys a non-IME keydown may mean (t3code's rule — file head). */
function keysFromEvent(e: KeyEventLike): string[] {
  const produced = e.key
  if (produced.length === 1 && /^[a-z]$/i.test(produced)) return [produced.toLowerCase()]
  const digit = /^Digit([0-9])$/.exec(e.code)
  if (digit) return [digit[1]]
  const punctuation = CODE_CHARACTERS.get(e.code)
  if (punctuation !== undefined) return [punctuation]
  // A keypad key means its digit or sign only while it produces a character — with NumLock off it produces End, Delete … (named below).
  const keypad = NUMPAD_CHARACTERS.get(e.code)
  if (keypad !== undefined && [...produced].length === 1) {
    // Alt alone + keypad digits is Windows Alt-code entry (Alt+0233 types é) — those digits are text, not alt+<digit>.
    const altCode = /^[0-9]$/.test(keypad) && e.altKey && !e.ctrlKey && !e.shiftKey && !e.metaKey
    return altCode ? [] : [keypad]
  }
  const named = NAMED_BY_KEY.get(produced) ?? functionKey(produced)
  if (named !== undefined) return [named]
  // Only a non-Latin letter (Hangul ㅛ on KeyY) also means its physical letter; a Latin letter outside a–z (AltGr ą, é) is text. (hangul-ok)
  if (isNonLatinLetter(produced)) {
    const physical = /^Key([A-Z])$/.exec(e.code)
    if (physical) return [physical[1].toLowerCase()]
  }
  return []
}

function modifiersOf(e: KeyEventLike): Set<Modifier> {
  const mods = new Set<Modifier>()
  if (e.ctrlKey) mods.add('ctrl')
  if (e.altKey) mods.add('alt')
  if (e.shiftKey) mods.add('shift')
  if (e.metaKey) mods.add('meta')
  return mods
}

function withModifiers(e: KeyEventLike, keys: string[]): KeyVerdict {
  if (keys.length === 0) return { kind: 'pass' }
  const mods = modifiersOf(e)
  return { kind: 'key', candidates: keys.map(k => joinKey(mods, k)) }
}

/**
 * Keeps [`CompositionFlag`] honest on every keydown, before [`classifyKeydown`]: a keydown that is not composing and not `229` closes
 * the flag, so an input that unmounts mid-syllable (its `compositionend` never comes) cannot leave it stuck open.
 */
export function noteKeydown(flag: CompositionFlag, e: Pick<KeyEventLike, 'isComposing' | 'keyCode'>): void {
  if (!e.isComposing && e.keyCode !== IME_KEYCODE) flag.open = false
}

/**
 * Steps 2–5 of the matching order. IME rules run in a fixed order and the first that applies decides (MDN keydown_event; paseo
 * `keyboard-ime.ts`):
 * 1. composing (`isComposing` or the window's flag open) → pass;
 * 2. `229` with ctrl, alt or meta held → a key from `code` (an idle Korean IME can report Ctrl+Shift+Y as `229` + `KeyY`, cf. xterm.js#6065);
 * 3. `229` on a non-character key (Escape, Enter, Tab, arrows, F-keys) → a key from `code`;
 * 4. any other `229` → pass (it belongs to the IME's next syllable).
 */
export function classifyKeydown(e: KeyEventLike, flag: CompositionFlag): KeyVerdict {
  if (e.isComposing || flag.open) return { kind: 'pass' }
  if (e.keyCode === IME_KEYCODE) {
    if (e.ctrlKey || e.altKey || e.metaKey) return fromCode(e)
    // Unverified: whether WebView2 under the Microsoft Korean IME reports these keys as 229 with their `code` is the U2 manual
    //   measurement still open (docs/unverified-tests.md); if it does not, this rule never applies and nothing is lost.
    if (isNonCharacterCode(e.code)) return fromCode(e)
    return { kind: 'pass' }
  }
  if (BARE_MODIFIER_KEYS.has(e.key)) return { kind: 'pass' }
  // AltGr surfaces as Ctrl+Alt on Windows; what it produces is text unless it is a letter or a decimal digit of any script (\p{Nd},
  //   t3code `matchesShortcut`, orca) — `²` and `³` are numbers (\p{No}) but not decimal digits.
  if (e.getModifierState('AltGraph') && !/^(\p{L}|\p{Nd})$/u.test(e.key)) return { kind: 'pass' }
  return withModifiers(e, keysFromEvent(e))
}

function fromCode(e: KeyEventLike): KeyVerdict {
  const key = keyFromCode(e.code)
  return withModifiers(e, key === undefined ? [] : [key])
}

/**
 * Opens [`CompositionFlag`] on `compositionstart` and closes it on `compositionend`, `focusin` and `focusout` anywhere in `target`
 * (capture phase, so a handler that stops propagation cannot hide them). Returns = disposer.
 */
export function trackComposition(target: Window, flag: CompositionFlag): () => void {
  const open = (): void => {
    flag.open = true
  }
  const close = (): void => {
    flag.open = false
  }
  target.addEventListener('compositionstart', open, true)
  target.addEventListener('compositionend', close, true)
  target.addEventListener('focusin', close, true)
  target.addEventListener('focusout', close, true)
  return () => {
    target.removeEventListener('compositionstart', open, true)
    target.removeEventListener('compositionend', close, true)
    target.removeEventListener('focusin', close, true)
    target.removeEventListener('focusout', close, true)
  }
}
