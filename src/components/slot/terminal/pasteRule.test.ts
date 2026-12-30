// The paste rule as a table (ADR-0584): every place times every kind of clipboard text.

import { describe, expect, it } from 'vitest'

import inputQueue from '../../../../crates/engram-dashboard-agent/src/transport/input_queue.rs?raw'
import { asOneLine, PASTE_MAX_BYTES, pasteData, pasteRule, type PastePlace } from './pasteRule'

const PLACES: { bracketed: boolean; powerShell: boolean; phone: boolean }[] = [true, false].flatMap(bracketed =>
  [true, false].flatMap(powerShell => [true, false].map(phone => ({ bracketed, powerShell, phone }))),
)
const place = (at: Partial<PastePlace>): PastePlace => ({ bracketed: false, powerShell: false, phone: false, ctrlV: false, ...at })
const inBracket = (text: string) => `\x1b[200~${text}\x1b[201~`

/** What the clipboard holds → what goes to a program without bracketed paste (a number: how many lines are asked about) and what stands in a bracket. */
const TEXTS: [name: string, text: string, bare: string | number, bracket: string][] = [
  ['one line', 'git status', 'git status', 'git status'],
  ['one line and a line break', 'git status\n', 'git status', 'git status\r'],
  ['one line, CRLF and blanks', 'git status\r\n  ', 'git status', 'git status\r  '],
  ['one line and a lone CR', 'git status\r', 'git status', 'git status\r'],
  ['several lines', 'a\nb\nc', 3, 'a\rb\rc'],
  ['several lines, CRLF', 'a\r\nb', 2, 'a\rb'],
  ['a lone CR between two', 'a\rb', 2, 'a\rb'],
  ['a blank line first', '\nrm x', 2, '\rrm x'],
  ['two lines and a line break', 'a\nb\n', 3, 'a\rb\r'],
  ['the end of a bracket', 'x\x1b[201~y', 'x[201~y', 'x\u{241b}[201~y'],
  ['an Enter as the Windows console reads it', 'x\x1b[13;28;13;1;0;1_', 'x[13;28;13;1;0;1_', 'x\u{241b}[13;28;13;1;0;1_'],
  ['Ctrl+C', 'a\x03b', 'ab', 'ab'],
  ['other C0 and DEL', 'a\x00\x08\x0b\x0c\x1fb\x7f', 'ab', 'ab'],
  ['C1, its own ESC[ among them', 'a\x80\x9b201~\x9fb', 'a201~b', 'a201~b'],
  ['a tab', 'a\tb', 'a\tb', 'a\tb'],
  ['no Latin', 'é 日本 🙂', 'é 日本 🙂', 'é 日本 🙂'],
]

describe('pasteRule', () => {
  describe.each(PLACES)('bracketed $bracketed · PowerShell $powerShell · phone $phone', at => {
    it.each(TEXTS)('%s', (_name, text, bare, bracket) => {
      const action = pasteRule(text, place(at))
      if (at.bracketed) expect(action).toEqual({ kind: 'send', data: inBracket(bracket) })
      else if (typeof bare === 'string') expect(action).toEqual({ kind: 'send', data: bare })
      else expect(action).toMatchObject({ kind: 'ask', lines: bare })
    })

    it.each([
      ['empty or only a picture', ''],
      ['only control characters', '\x03\x00'],
    ])('%s: the empty bracket tells the program, but not from a phone', (_name, text) => {
      expect(pasteRule(text, place(at))).toEqual(at.bracketed && !at.phone ? { kind: 'send', data: inBracket('') } : { kind: 'nothing' })
    })

    it('Ctrl+V goes to a PowerShell that has no bracketed paste, not from a phone; any other way pastes the text', () => {
      const shell = at.powerShell && !at.bracketed && !at.phone
      for (const text of ['', 'a', 'a\nb']) {
        expect(pasteRule(text, place({ ...at, ctrlV: true })).kind === 'shell').toBe(shell)
        expect(pasteRule(text, place(at)).kind).not.toBe('shell')
      }
    })
  })

  it('only a line break and nothing else: nothing to paste', () => {
    expect(pasteRule('\n', place({}))).toEqual({ kind: 'nothing' })
  })
})

describe('the preview of the question', () => {
  const preview = (text: string) => {
    const action = pasteRule(text, place({}))
    return action.kind === 'ask' ? action.preview : null
  }

  it('three lines, and a sign for the rest', () => {
    expect(preview('a\nb')).toEqual(['a', 'b'])
    expect(preview('a\nb\nc')).toEqual(['a', 'b', 'c'])
    expect(preview('a\r\nb\rc\nd\ne')).toEqual(['a', 'b', 'c', '…'])
  })

  it('30 characters a line, whole ones', () => {
    const line = 'x'.repeat(30)
    expect(preview(`${line}\n${line}y`)).toEqual([line, `${line}…`])
    expect(preview(`${'🙂'.repeat(30)}\n${'🙂'.repeat(31)}`)).toEqual(['🙂'.repeat(30), `${'🙂'.repeat(30)}…`])
  })

  it('shows the control characters the clipboard holds', () => {
    expect(preview('a\x1b[201~\tb\x9b\nc')).toEqual(['a\\x1b[201~\\tb\\x9b', 'c'])
  })
})

it("the limit is the daemon's", () => {
  const factors = /INPUT_QUEUE_MAX_BYTES: usize = ([\d *]+);/.exec(inputQueue)![1].split('*').map(Number)
  expect(PASTE_MAX_BYTES).toBe(factors.reduce((a, b) => a * b))
})

describe('what the answer sends', () => {
  it('every line, cleaned; as one line the breaks go and nothing takes their place', () => {
    const text = 'a\r\nb\x03\rc\nd\n'
    expect(pasteData(text, false)).toBe('a\rb\rc\rd\r')
    expect(pasteData(asOneLine(text), false)).toBe('abcd')
    expect(pasteData(asOneLine(text), true)).toBe(inBracket('abcd'))
  })
})
