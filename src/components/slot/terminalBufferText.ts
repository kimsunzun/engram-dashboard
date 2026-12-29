import type { Terminal } from '@xterm/xterm'

/**
 * The text of the screen `terminal` shows and of its scrollback: one line per line of output, whatever rows it is wrapped over, without blanks at the end
 * of a line and without empty lines at the end. In a full-screen program the scrollback is not part of it, as it is not in the terminal.
 */
export function terminalBufferText(terminal: Terminal): string {
  const { active } = terminal.buffer
  const lines: string[] = []
  for (let i = 0; i < active.length; i++) {
    const row = active.getLine(i)!
    const next = active.getLine(i + 1)
    const wraps = next?.isWrapped === true
    // Blanks at the end of a row that goes on are part of the line.
    let text = row.translateToString(!wraps)
    // Except the cell left over where a wide character did not fit.
    const last = row.getCell(row.length - 1)
    if (wraps && last?.getChars() === '' && last.getWidth() === 1 && next.getCell(0)?.getWidth() === 2) text = text.slice(0, -1)
    if (row.isWrapped && lines.length > 0) lines[lines.length - 1] += text
    else lines.push(text)
  }
  return lines
    .map(line => line.trimEnd())
    .join('\n')
    .trimEnd()
}
