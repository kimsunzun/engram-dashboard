import fc from 'fast-check'
import { describe, expect, it } from 'vitest'

import { PLAIN_TEXT_START, takePlainText } from './terminalPlainText'

/** Feeds the chunks one after another, as DomSlot does. */
function feed(chunks: string[]): { text: string; held: string } {
  let text = ''
  let state = PLAIN_TEXT_START
  for (const chunk of chunks) {
    const next = takePlainText(state, chunk)
    text += next.text
    state = next.state
  }
  return { text, held: state.held }
}

/** One chunk that follows an unfinished `held`. */
function take(held: string, chunk: string): { text: string; held: string } {
  const { text, state } = takePlainText({ ...PLAIN_TEXT_START, held }, chunk)
  return { text, held: state.held }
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
        expect(feed(cutAt(s, at))).toEqual(take('', s))
      }),
      { numRuns: 5000 },
    )
  })
})

describe('takePlainText — an unfinished sequence', () => {
  it.each(['\x1b', '\x1b[', '\x1b[3', '\x1b[38;5', '\x1b[?25', '\x1b[2 '])('%j at the end is held, the text before it is shown', tail => {
    expect(take('', `ok${tail}`)).toEqual({ text: 'ok', held: tail })
  })

  it.each([
    ['body', '\x1b]0;tit', 'le\x07'],
    ['ST cut in two', '\x1b]0;title\x1b', '\\'],
    ['body longer than the held limit', `\x1b]0;${'x'.repeat(5000)}`, 'y\x07'],
  ])('an open OSC never shows its text — %s', (_name, first, second) => {
    const open = take('', `ok${first}`)
    expect(open.text).toBe('ok')
    expect(open.held.length).toBeLessThan(5)
    expect(take(open.held, `${second} done`)).toEqual({ text: ' done', held: '' })
  })

  it('an OSC cancelled by another sequence shows neither', () => {
    expect(take('', '\x1b]0;title\x1b[31mred')).toEqual({ text: 'red', held: '' })
  })

  it('a CSI that never ends is let go after a bounded length', () => {
    const endless = `\x1b[${'1'.repeat(300)}`
    expect(take('', endless)).toEqual({ text: endless, held: '' })
  })
})

describe('takePlainText — cursor forward', () => {
  it('a move wider than any row is cut to a bound', () => {
    expect(take('', 'a\x1b[99999999999999999999999Cb').text).toBe(`a${' '.repeat(600)}b`)
  })
})

describe('takePlainText — cursor position', () => {
  // This string and the next are what ConPTY of Windows 11 (26200) wrote for the command, shortened and with English text.
  it('cmd dir: the text after a blank line stands on a line of its own', () => {
    const raw =
      '\x1b[2J\x1b[m\x1b[H Volume in drive I\r\n\x1b]0;cmd.exe\x07 Volume Serial Number\x1b[4;1H Directory of I:\\app\x1b[6;1H<DIR>  .\r\n<DIR>  ..\r\n'
    expect(feed([raw]).text).toBe(' Volume in drive I\r\n Volume Serial Number\n\n Directory of I:\\app\n\n<DIR>  .\r\n<DIR>  ..\r\n')
  })

  it('Get-ChildItem: two blank lines stay two', () => {
    const raw = '\x1b[HPS I:\\app>gci\r\n\r\n\x1b[?25l\r\n    Directory: I:\\app\x1b[7;1HMode   Name\r\n----   ----\r\n'
    expect(feed([raw]).text).toBe('PS I:\\app>gci\r\n\r\n\r\n    Directory: I:\\app\n\n\nMode   Name\r\n----   ----\r\n')
  })

  it('a line indented by a tab keeps its column', () => {
    expect(feed(['\x1b[21;1Hone\x1b[23;9Htabbed']).text).toBe(`one\n\n${' '.repeat(8)}tabbed`)
  })

  it('any cuts give what the whole gives', () => {
    const raw = fc
      .array(fc.constantFrom('\x1b[H', '\x1b[3H', '\x1b[5;1H', '\x1b[7;9H', '\x1b[12;40H', '\n', '\r\n', 'a'), { maxLength: 12 })
      .map(parts => `\x1b[H${parts.join('')}`)
    fc.assert(
      fc.property(raw, cuts, (s, at) => {
        expect(feed(cutAt(s, at))).toEqual(feed([s]))
      }),
      { numRuns: 1000 },
    )
  })

  it.each([
    ['same row', '\x1b[30;1HPS> gci\x1b[30;5Hgci src', 'PS> gcigci src'],
    ['further up', '\x1b[24;1Hlong lin\r\n\x1b[23;8Hne', 'long lin\r\nne'],
    ['first one, when the output is joined in the middle', 'PS> gci\x1b[30;5Hgci src', 'PS> gcigci src'],
  ])('a position that is not known to go down adds nothing — %s', (_name, raw, shown) => {
    expect(feed([raw]).text).toBe(shown)
  })

  it('output that scrolled past the last position does not count as a move down', () => {
    expect(feed([`\x1b[30;1Ha${'\r\n'.repeat(50)}\x1b[45;1Hb`]).text).toBe(`a${'\r\n'.repeat(50)}b`)
  })

  it('a full-screen program gets at most three blank lines for one move, whatever the move', () => {
    const frame = '\x1b[Htop\x1b[24;1Hstatus'
    expect(feed([frame, frame, '\x1b[999999999;1Hend']).text).toBe('top\n\n\n\nstatustop\n\n\n\nstatus\n\n\n\nend')
  })
})
