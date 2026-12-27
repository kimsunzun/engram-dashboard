import fc from 'fast-check'
import { describe, expect, it } from 'vitest'

import { takePlainText } from './terminalPlainText'

/** Feeds the chunks one after another, as DomSlot does. */
function feed(chunks: string[]): { text: string; held: string } {
  return chunks.reduce(
    (acc, chunk) => {
      const next = takePlainText(acc.held, chunk)
      return { text: acc.text + next.text, held: next.held }
    },
    { text: '', held: '' },
  )
}

function cutAt(s: string, cuts: number[]): string[] {
  const at = [0, ...cuts.map(c => c % (s.length + 1)).sort((a, b) => a - b), s.length]
  return at.slice(1).map((end, i) => s.slice(at[i], end))
}

const cuts = fc.array(fc.nat(), { maxLength: 6 })

describe('takePlainText — text cut into chunks', () => {
  it('text and finished sequences give their text whatever the cuts, and nothing stays held', () => {
    // [what the terminal gets, what is shown]
    const part = fc.oneof(
      fc.constantFrom<[string, string]>(
        ['\x1b[0m', ''],
        ['\x1b[38;2;1;2;3m', ''],
        ['\x1b[?25l', ''],
        ['\x1b[2 q', ''],
        ['\x1b[12;40H', ''],
        ['\x1b[C', ' '],
        ['\x1b[0C', ' '],
        ['\x1b[12C', ' '.repeat(12)],
        ['\x1b]0;a title\x07', ''],
        ['\x1b]8;;https://example.com/C\x1b\\', ''],
        [`\x1b]52;c;${'QUJD'.repeat(200)}\x07`, ''],
        ['\x1bM', ''],
      ),
      fc.string({ unit: fc.constantFrom('a', 'C', 'm', '3', ';', '[', ']', '\\', ' ', '\n', 'é', '😀') }).map((s): [string, string] => [s, s]),
    )
    fc.assert(
      fc.property(fc.array(part, { maxLength: 8 }), cuts, (parts, at) => {
        const raw = parts.map(p => p[0]).join('')
        expect(feed(cutAt(raw, at))).toEqual({ text: parts.map(p => p[1]).join(''), held: '' })
      }),
      { numRuns: 1000 },
    )
  })

  it('unfinished and cancelled sequences too: any cuts give what the whole gives', () => {
    const raw = fc.string({
      unit: fc.constantFrom('\x1b', '\x1b', '[', ']', '\\', '\x07', '3', ';', '?', ' ', 'C', 'm', 'M', 'a'),
      maxLength: 40,
    })
    fc.assert(
      fc.property(raw, cuts, (s, at) => {
        expect(feed(cutAt(s, at))).toEqual(takePlainText('', s))
      }),
      { numRuns: 5000 },
    )
  })
})

describe('takePlainText — an unfinished sequence', () => {
  it.each(['\x1b', '\x1b[', '\x1b[3', '\x1b[38;5', '\x1b[?25', '\x1b[2 '])('%j at the end is held, the text before it is shown', tail => {
    expect(takePlainText('', `ok${tail}`)).toEqual({ text: 'ok', held: tail })
  })

  it.each([
    ['body', '\x1b]0;tit', 'le\x07'],
    ['ST cut in two', '\x1b]0;title\x1b', '\\'],
    ['body longer than the held limit', `\x1b]0;${'x'.repeat(5000)}`, 'y\x07'],
  ])('an open OSC never shows its text — %s', (_name, first, second) => {
    const open = takePlainText('', `ok${first}`)
    expect(open.text).toBe('ok')
    expect(open.held.length).toBeLessThan(5)
    expect(takePlainText(open.held, `${second} done`)).toEqual({ text: ' done', held: '' })
  })

  it('an OSC cancelled by another sequence shows neither', () => {
    expect(takePlainText('', '\x1b]0;title\x1b[31mred')).toEqual({ text: 'red', held: '' })
  })

  it('a CSI that never ends is let go after a bounded length', () => {
    const endless = `\x1b[${'1'.repeat(300)}`
    expect(takePlainText('', endless)).toEqual({ text: endless, held: '' })
  })
})

describe('takePlainText — cursor forward', () => {
  it('a move wider than any row is cut to a bound', () => {
    expect(takePlainText('', 'a\x1b[99999999999999999999999Cb').text).toBe(`a${' '.repeat(600)}b`)
  })
})
