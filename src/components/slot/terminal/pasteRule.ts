// What a paste into a terminal does with the clipboard's text: the one rule every paste goes through, whatever started it (a key or the system). Pure: the
//   page's side is `useTerminalPaste.tsx`.
// A paste must never run something the person did not expect, so the text is cleaned before anything else, and one of several lines is sent
//   unasked only to a program that says it takes a paste as one (bracketed paste).
// ADR-0584

/** Where the text goes. */
export interface PastePlace {
  /** The program has bracketed paste on (mode 2004). */
  bracketed: boolean
  /** The program the terminal was opened with is a PowerShell. */
  powerShell: boolean
  /** The page runs on a phone: its clipboard is not the PC's. */
  phone: boolean
  /** Ctrl+V was pressed: PowerShell can answer that key itself. */
  ctrlV: boolean
}

export type PasteAction =
  | { kind: 'nothing' }
  /** The key goes to the program as 0x16; it reads the clipboard itself. */
  | { kind: 'shell' }
  | { kind: 'send'; data: string }
  | { kind: 'ask'; lines: number; preview: string[] }

/** Command id of a paste (`commands/terminalCommands.ts`): a refused one is told under its name. */
export const PASTE_COMMAND = 'terminal.paste'

/**
 * The longest text that is pasted, in bytes as they are sent. ★It is the daemon's own limit for what waits to be written to a program★
 * (`INPUT_QUEUE_MAX_BYTES` in `crates/engram-dashboard-agent/src/transport/input_queue.rs`), which refuses more. Asked here first: input goes to the daemon
 * as a JSON list of numbers, up to four characters a byte, and a message over the link's 16 MiB ends the link, for every agent.
 */
export const PASTE_MAX_BYTES = 2 * 1024 * 1024

/** Ctrl+V as a terminal sends it. */
export const CTRL_V = '\x16'

const LINE_BREAK = /\r\n|\n|\r/g
/** C0, DEL and C1 but tab, LF and CR (Windows Terminal `FilterStringForPaste`). */
const CONTROLS = /[\x00-\x08\x0b\x0c\x0e-\x1f\x7f-\x9f]/g
/** The visible sign xterm.js puts for ESC inside a bracket (its PR #5716). */
const ESC_SIGN = '\u{241b}'

const PREVIEW_LINES = 3
const PREVIEW_CHARACTERS = 30

/**
 * `text` as the program gets it: cleaned, each line break as the Enter key sends it, in the bracket when `bracketed`. ★Without the cleaning a paste runs
 * by itself★: the Windows console reads some ESC sequences as key presses, Enter among them, and `ESC[201~` ends the bracket.
 */
export function pasteData(text: string, bracketed: boolean): string {
  const lines = text.replace(LINE_BREAK, '\r')
  if (!bracketed) return lines.replace(CONTROLS, '')
  return `\x1b[200~${lines.replace(/\x1b/g, ESC_SIGN).replace(CONTROLS, '')}\x1b[201~`
}

/** More than `PASTE_MAX_BYTES`, however it is sent: in the bracket it is longest. */
export function tooLargeToPaste(text: string): boolean {
  return new TextEncoder().encode(pasteData(text, true)).length > PASTE_MAX_BYTES
}

/**
 * `text`, inserted as typing is, holds what no typing inserts at once: a line break among other text, or a control character. A line break alone is a
 * keyboard's Enter.
 */
export function isNoTyping(text: string): boolean {
  return text.search(/[\x00-\x1f\x7f-\x9f]/) !== -1 && text.replace(LINE_BREAK, '\r') !== '\r'
}

/** [Paste as one line]: the line breaks go and nothing takes their place (VS Code). */
export function asOneLine(text: string): string {
  return text.replace(LINE_BREAK, '')
}

export function pasteRule(text: string, { bracketed, powerShell, phone, ctrlV }: PastePlace): PasteAction {
  if (ctrlV && powerShell && !bracketed && !phone) return { kind: 'shell' }
  if (bracketed) {
    const data = pasteData(text, true)
    // An empty bracket is how a program learns of a paste without text: a picture, which it then reads itself, from the PC's clipboard.
    return phone && data === pasteData('', true) ? { kind: 'nothing' } : { kind: 'send', data }
  }
  const lines = text.split(LINE_BREAK)
  // A copied command often ends in a line break; it goes, so the command waits for the person's Enter.
  if (lines.length === 1 || (lines.length === 2 && lines[1].trim() === '')) {
    const data = pasteData(lines[0], false)
    return data === '' ? { kind: 'nothing' } : { kind: 'send', data }
  }
  const preview = lines.slice(0, PREVIEW_LINES).map(previewLine)
  if (lines.length > PREVIEW_LINES) preview.push('…')
  return { kind: 'ask', lines: lines.length, preview }
}

function previewLine(line: string): string {
  // Only the start is spread into characters: a clipboard can hold one line of many megabytes.
  const characters = [...line.slice(0, 2 * PREVIEW_CHARACTERS + 2)]
  const shown = characters.slice(0, PREVIEW_CHARACTERS).join('')
  const escaped = shown.replace(/[\x00-\x1f\x7f-\x9f]/g, c => (c === '\t' ? '\\t' : `\\x${c.charCodeAt(0).toString(16).padStart(2, '0')}`))
  return characters.length > PREVIEW_CHARACTERS ? `${escaped}…` : escaped
}
