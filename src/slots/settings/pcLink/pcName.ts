// The PC name rule, checked in the PC connection tab before a name is sent, so a refused name gets a line in the UI language
//   instead of the daemon's English refusal. Each field gives an empty name its own meaning (the Add dialog: the ID end; This PC: the
//   computer name; the Edit dialog: [Save] off), so the empty rule is the fields', not this check's.
// ★Promise: mirrors `check_name` and `is_invisible` in crates/engram-dashboard-daemon/src/link/peer/trusted.rs★ — change both together.
//   `pcName.test.ts` reads that file: it pins both functions as reviewed copies (any edit there fails it until this side is reviewed),
//   compares the byte limit and the ranges, and checks this side's classes against Rust's on every BMP code point. The daemon still
//   checks: a name it refuses (the rules drifted) shows its refusal as before.

/** Longest PC name, in UTF-8 bytes — `MAX_NAME_BYTES` in trusted.rs. */
export const MAX_NAME_BYTES = 256

/**
 * The code point ranges `is_invisible` refuses (Unicode 16.0 general category Cf together with the Default_Ignorable_Code_Point
 * property), copied from trusted.rs rather than read from `\p{…}` so both sides refuse the same characters whatever Unicode version
 * the webview has.
 */
export const INVISIBLE: readonly (readonly [number, number])[] = [
  [0x00ad, 0x00ad],
  [0x034f, 0x034f],
  [0x0600, 0x0605],
  [0x061c, 0x061c],
  [0x06dd, 0x06dd],
  [0x070f, 0x070f],
  [0x0890, 0x0891],
  [0x08e2, 0x08e2],
  [0x115f, 0x1160],
  [0x17b4, 0x17b5],
  [0x180b, 0x180f],
  [0x200b, 0x200f],
  [0x202a, 0x202e],
  [0x2060, 0x206f],
  [0x3164, 0x3164],
  [0xfe00, 0xfe0f],
  [0xfeff, 0xfeff],
  [0xffa0, 0xffa0],
  [0xfff0, 0xfffb],
  [0x110bd, 0x110bd],
  [0x110cd, 0x110cd],
  [0x13430, 0x1343f],
  [0x1bca0, 0x1bca3],
  [0x1d173, 0x1d17a],
  [0xe0000, 0xe0fff],
]

// Rust `char::is_whitespace` is the White_Space property and `char::is_control` the general category Cc.
const SPACE_OR_CONTROL = /[\p{White_Space}\p{Cc}]/u
const SPACE = /\p{White_Space}/u

/**
 * Rust `str::trim`, which the daemon applies before `check_name`: White_Space at either end. JS `trim()` differs (it keeps U+0085 and
 * drops U+FEFF), so a name is checked as the daemon reads it. Scanned from each end, not with a regex: an anchored `\s+$` retries at
 * every position of a long inner run of spaces, and a pasted name of 64,000 spaces took seconds. Every White_Space character is in the
 * BMP, so one UTF-16 unit at a time is enough.
 */
export function daemonTrim(name: string): string {
  let start = 0
  let end = name.length
  while (start < end && SPACE.test(name[start])) start++
  while (end > start && SPACE.test(name[end - 1])) end--
  return name.slice(start, end)
}

function isInvisible(codePoint: number): boolean {
  return INVISIBLE.some(([lo, hi]) => codePoint >= lo && codePoint <= hi)
}

/**
 * The line for a PC name the daemon would refuse, else `null` — `name` as it is sent. An empty name is `null` (file head); a name
 * the daemon trims to nothing (U+0085 alone, say) is refused for its characters — the daemon refuses it as empty.
 */
export function pcNameError(name: string): 'pcLink.nameTooLong' | 'pcLink.nameCharacters' | null {
  if (name === '') return null
  const word = daemonTrim(name)
  if (word === '') return 'pcLink.nameCharacters'
  if (new TextEncoder().encode(word).length > MAX_NAME_BYTES) return 'pcLink.nameTooLong'
  for (const ch of word) {
    if (ch === '@' || SPACE_OR_CONTROL.test(ch) || isInvisible(ch.codePointAt(0)!)) return 'pcLink.nameCharacters'
  }
  return null
}

/**
 * The line for a phone name the daemon would refuse, else `null`: a PC name's rule, but plain spaces may stand between the words — mirrors
 * `check_phone_name` in trusted.rs (`pcName.test.ts` reads it). An empty name is `null`, as above.
 */
export function phoneNameError(name: string): 'pcLink.nameTooLong' | 'phones.nameCharacters' | null {
  if (new TextEncoder().encode(name).length > MAX_NAME_BYTES) return 'pcLink.nameTooLong'
  return pcNameError(name.replace(/ /g, '')) === null ? null : 'phones.nameCharacters'
}
