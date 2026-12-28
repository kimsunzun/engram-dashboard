// Terminal output bytes → the plain text DomSlot shows. Not a terminal emulator: text is only appended, never placed on a grid.
//
// Of the control sequences only two put something in the text: cursor forward (CSI n C), and a cursor position (CSI row;col H) that goes down.
// The others that are matched are dropped. So this is not shown right:
//   - any other cursor move, an erase or a screen switch: a redrawn screen shows every drawing one after another, and columns set by CSI G are lost
//   - a cursor position on the same row or further up is dropped, so what follows joins the text before it (a prompt line that is drawn again)
//   - a cursor position that goes down gives one blank line too many for every wrapped row since the last position, up to MAX_BLANK_LINES: the row's width is not known here
//   - the row does not follow a screen switch (CSI ?1049h / l): the first cursor position after a full-screen program ends can join one line to the text before it or give up to MAX_BLANK_LINES blank lines too many
//   - cursor forward over cells that hold text shows blanks, not that text
//   - sequences the pattern does not match (ESC 7, ESC ( B, CSI with > or : …) stay in the text as they came, and so does the body of a DCS, SOS, PM or APC
//   - CAN, SUB and the one-byte ST do not end an open OSC here, as they do in a terminal: its text stays hidden up to the next ESC or BEL

// ConPTY writes a run of blanks as an erase plus a cursor move, and TUIs step over blank cells the same way; dropping the move joins the words.
// The cursor stops at the right edge of the row, and the row's width is not known here: a 4K-wide window at 100 % scale holds about 550 cells of the 13px terminal font.
const MAX_FORWARD_COLUMNS = 600

// While its screen is not full yet, ConPTY writes a blank line as CSI row;col H to the next line with text instead of a newline (a jump of one row stays CR LF).
// The bound is for full-screen programs, which move down on every redraw. 3 = the longest run seen in ordinary output (PowerShell after Format-List, Windows 11 26200).
const MAX_BLANK_LINES = 3

// Stops a CSI without a final byte from being held without end. Real ones are far shorter; a longer one is let through as text.
const MAX_HELD_LEN = 256

// In this order: newline · cursor forward (group 1 = columns) · cursor position (groups 2 and 3 = row and column) · CSI · OSC up to BEL, ST or the ESC of another sequence, which cancels it · a sequence the text ends inside of (group 4) · 2-byte ESC. The 2-byte range leaves out `[` and `]`: they start the CSI and OSC above.
// eslint-disable-next-line no-control-regex
const SEQUENCE = /\n|\x1b\[([0-9]*)C|\x1b\[([0-9]*)(?:;([0-9]*))?H|\x1b\[[0-9;?]*[ -/]*[@-~]|\x1b\][^\x07\x1b]*(?:\x07|\x1b\\|(?=\x1b[^\\]))|(\x1b(?:\[[0-9;?]*[ -/]*|\][^\x07\x1b]*\x1b?)?$)|\x1b[@-Z\\^_]/g

/** What one chunk leaves for the next. */
export interface PlainTextState {
  /** The start of a sequence the chunk ends inside of, never finished output. */
  held: string
  /** The cursor's row as far as newlines and cursor positions tell. Infinity = not known: a replay can begin in the middle of the output, so no move counts as down before the first position. */
  row: number
}

export const PLAIN_TEXT_START: PlainTextState = { held: '', row: Infinity }

/** The text of `chunk` and the state to pass with the next one. */
export function takePlainText(state: PlainTextState, chunk: string): { text: string; state: PlainTextState } {
  let held = ''
  let row = state.row
  const text = (state.held + chunk).replace(
    SEQUENCE,
    (seq: string, columns?: string, toRow?: string, toColumn?: string, unfinished?: string) => {
      if (seq === '\n') {
        row += 1
        return seq
      }
      if (columns !== undefined) return ' '.repeat(Math.min(Number(columns) || 1, MAX_FORWARD_COLUMNS))
      if (toRow !== undefined) {
        const from = row
        row = Number(toRow) || 1
        if (row <= from) return ''
        const blanks = Math.min((Number(toColumn) || 1) - 1, MAX_FORWARD_COLUMNS)
        return '\n'.repeat(Math.min(row - from, MAX_BLANK_LINES + 1)) + ' '.repeat(blanks)
      }
      if (unfinished === undefined) return ''
      if (seq.startsWith('\x1b]')) {
        // An OSC body is never shown, so only the fact that one is open is held, whatever its length.
        held = seq.endsWith('\x1b') ? '\x1b]\x1b' : '\x1b]'
        return ''
      }
      if (seq.length > MAX_HELD_LEN) return seq
      held = seq
      return ''
    },
  )
  return { text, state: { held, row } }
}
