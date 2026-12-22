// ADR-0509: a Korean particle after a variable value follows the value's last character, with the pair form as fallback — the
//   frontend twin of the daemon's `ko::particle` (`crates/engram-dashboard-base/src/ko.rs`). Both are tested against
//   `crates/engram-dashboard-base/src/ko_particle_cases.tsv`: change the rule, both helpers and that table together.
// `applyParticles` runs at every place a real value goes into a template — `t()` interpolation (`index.ts`) and `Sentence`
//   (`slots/settings/pcLink/peerUi.tsx`, which keeps the value an isolated text node) — so `ko.ts` keeps whichever form it was
//   written with. A new place that puts a value into a translated template calls it too.

// hangul-ok-begin
import type { Lang } from './index'

/** The particle pairs the rule knows, by what the particle marks: 을/를, 이/가, 은/는, 으로/로. */
export type Particle = 'object' | 'subject' | 'topic' | 'direction'

/** Trailing marks read through before the last character (a value shown between 「 」 or “ ”). */
export const CLOSING_MARKS = '」”’)]'

/** [no final, a final, unknown — the pair form]; for `direction` a ㄹ final takes the no-final form. */
const FORMS: Record<Particle, readonly [string, string, string]> = {
  object: ['를', '을', '을(를)'],
  subject: ['가', '이', '이(가)'],
  topic: ['는', '은', '은(는)'],
  direction: ['로', '으로', '(으)로'],
}

type Final = 'none' | 'rieul' | 'other' | 'unknown'

/** Korean readings of the digits: 영 일 이 삼 사 오 육 칠 팔 구. */
const DIGIT_FINAL: Record<string, Final> = {
  '0': 'other', '1': 'rieul', '2': 'none', '3': 'other', '4': 'none',
  '5': 'none', '6': 'other', '7': 'rieul', '8': 'rieul', '9': 'none',
}

function finalOf(value: string): Final {
  const chars = Array.from(value)
  while (chars.length > 0 && CLOSING_MARKS.includes(chars[chars.length - 1])) chars.pop()
  if (chars.length === 0) return 'unknown'
  const last = chars[chars.length - 1]
  const code = last.codePointAt(0) as number
  if (code >= 0xac00 && code <= 0xd7a3) {
    const jong = (code - 0xac00) % 28
    return jong === 0 ? 'none' : jong === 8 ? 'rieul' : 'other'
  }
  return DIGIT_FINAL[last] ?? 'unknown'
}

/** The form of `pair` that follows `value` — append it right after the value as shown (its closing marks included). */
export function particle(value: string, pair: Particle): string {
  const [none, final, unknown] = FORMS[pair]
  switch (finalOf(value)) {
    case 'none':
      return none
    case 'rieul':
      return pair === 'direction' ? none : final
    case 'other':
      return final
    case 'unknown':
      return unknown
  }
}

/** Every way a particle may be written right after a value, by its pair — the pair forms too: `t()` writes one after a value given as a `{word}` token, and `Sentence` picks again from the real value. */
const WRITTEN: Record<string, Particle> = {}
for (const [pair, forms] of Object.entries(FORMS) as Array<[Particle, readonly string[]]>) {
  for (const form of forms) WRITTEN[form] = pair
}

const escapeRegex = (s: string): string => s.replace(/[\\^$.*+?()[\]{}|-]/g, '\\$&')

/**
 * A `{word}` token, closing marks only, then a particle followed by a space, punctuation other than `(`, or the end. A longer form
 * is tried first, and no form may be followed by `(`, so a pair form such as `을(를)` is rewritten whole or left alone — never read
 * as `을` plus text. The token grammar is `WORD_PLACEHOLDER`'s (`index.ts`, FIX A) — `koParticle.test.ts` checks that this source
 * starts with it.
 */
export const ATTACHED_PARTICLE = new RegExp(
  String.raw`\{(\w+)\}` +
    `([${escapeRegex(CLOSING_MARKS)}]*)` +
    `(${Object.keys(WRITTEN).sort((a, b) => b.length - a.length).map(escapeRegex).join('|')})` +
    String.raw`(?=$|[\s\p{P}])(?!\()`,
  'gu',
)

/**
 * `text` with every particle attached to a `{word}` token of `values` rewritten to the form that value takes — Korean only;
 * the tokens stay for the caller to fill. A token not in `values` keeps its particle as written.
 */
export function applyParticles(text: string, values: Record<string, string>, lang: Lang): string {
  if (lang !== 'ko') return text
  return text.replace(ATTACHED_PARTICLE, (whole, name: string, marks: string, written: string) =>
    Object.prototype.hasOwnProperty.call(values, name) ? `{${name}}${marks}${particle(values[name], WRITTEN[written])}` : whole,
  )
}
// hangul-ok-end
