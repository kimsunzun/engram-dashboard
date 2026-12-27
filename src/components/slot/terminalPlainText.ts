// Terminal output bytes → the plain text DomSlot shows. Not a terminal emulator: text is only appended, never placed on a grid.
//
// Of the control sequences only cursor forward (CSI n C) puts something in the text; the others that are matched are dropped. So this is not shown right:
//   - any other cursor move, an erase or a screen switch: a redrawn screen shows every drawing one after another, and columns set by CSI G/H are lost
//   - cursor forward over cells that hold text shows blanks, not that text
//   - sequences the pattern does not match (ESC 7, ESC ( B, CSI with > or : …) stay in the text as they came, and so does the body of a DCS, SOS, PM or APC
//   - CAN, SUB and the one-byte ST do not end an open OSC here, as they do in a terminal: its text stays hidden up to the next ESC or BEL

// ConPTY writes a run of blanks as an erase plus a cursor move, and TUIs step over blank cells the same way; dropping the move joins the words.
// The cursor stops at the right edge of the row, and the row's width is not known here: a 4K-wide window at 100 % scale holds about 550 cells of the 13px terminal font.
const MAX_FORWARD_COLUMNS = 600

// Stops a CSI without a final byte from being held without end. Real ones are far shorter; a longer one is let through as text.
const MAX_HELD_LEN = 256

// In this order: cursor forward (group 1 = columns) · CSI · OSC up to BEL, ST or the ESC of another sequence, which cancels it · a sequence the text ends inside of (group 2) · 2-byte ESC. The 2-byte range leaves out `[` and `]`: they start the CSI and OSC above.
// eslint-disable-next-line no-control-regex
const SEQUENCE = /\x1b\[([0-9]*)C|\x1b\[[0-9;?]*[ -/]*[@-~]|\x1b\][^\x07\x1b]*(?:\x07|\x1b\\|(?=\x1b[^\\]))|(\x1b(?:\[[0-9;?]*[ -/]*|\][^\x07\x1b]*\x1b?)?$)|\x1b[@-Z\\^_]/g

/** The text of `chunk` and what to pass as `held` with the next one: the start of a sequence the chunk ends inside of, never finished output. */
export function takePlainText(held: string, chunk: string): { text: string; held: string } {
  let rest = ''
  const text = (held + chunk).replace(SEQUENCE, (seq: string, columns?: string, unfinished?: string) => {
    if (columns !== undefined) return ' '.repeat(Math.min(Number(columns) || 1, MAX_FORWARD_COLUMNS))
    if (unfinished === undefined) return ''
    if (seq.startsWith('\x1b]')) {
      // An OSC body is never shown, so only the fact that one is open is held, whatever its length.
      rest = seq.endsWith('\x1b') ? '\x1b]\x1b' : '\x1b]'
      return ''
    }
    if (seq.length > MAX_HELD_LEN) return seq
    rest = seq
    return ''
  })
  return { text, held: rest }
}
