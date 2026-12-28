// A finger drags a terminal up and down: xterm scrolls its older output by wheel and scrollbar only. The slot's scroller, which holds a terminal higher than the slot, moves first
//   towards older output and last towards newer, so the two feel like one page. Sideways is the browser's own (`touch-action: pan-x` on the scroller).
// A program with a screen of its own (the alternate buffer) has no older output here, and gets no wheel events from a finger.
// ADR-0555

import type { Terminal } from '@xterm/xterm'

export function panTerminal(scroller: HTMLElement, terminal: Terminal, rowHeight: () => number): () => void {
  let last: { id: number; y: number } | null = null
  /** Less than a row, not scrolled yet. */
  let rest = 0

  const scrollOutput = (px: number) => {
    const row = rowHeight()
    if (row <= 0) return
    rest += px
    const lines = Math.trunc(rest / row)
    rest -= lines * row
    if (lines !== 0) terminal.scrollLines(lines)
  }
  const down = (e: PointerEvent) => {
    if (e.pointerType !== 'touch' || !e.isPrimary) return
    last = { id: e.pointerId, y: e.clientY }
    rest = 0
  }
  const move = (e: PointerEvent) => {
    if (last === null || e.pointerId !== last.id) return
    const dy = e.clientY - last.y
    last.y = e.clientY
    if (dy > 0) {
      const before = Math.min(dy, scroller.scrollTop)
      scroller.scrollTop -= before
      scrollOutput(before - dy)
    } else if (dy < 0) {
      const { baseY, viewportY } = terminal.buffer.active
      const newer = Math.min(-dy, Math.max(0, (baseY - viewportY) * rowHeight() - rest))
      scrollOutput(newer)
      scroller.scrollTop += -dy - newer
    }
  }
  const end = (e: PointerEvent) => {
    if (e.pointerId === last?.id) last = null
  }

  scroller.addEventListener('pointerdown', down)
  scroller.addEventListener('pointermove', move)
  scroller.addEventListener('pointerup', end)
  scroller.addEventListener('pointercancel', end)
  return () => {
    scroller.removeEventListener('pointerdown', down)
    scroller.removeEventListener('pointermove', move)
    scroller.removeEventListener('pointerup', end)
    scroller.removeEventListener('pointercancel', end)
  }
}
