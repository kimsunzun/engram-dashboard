// The width a node of the reference graph needs to show its texts in full, measured before the layout in the font it is drawn with.
// ★The numbers are those of `.rg-node`, `.rg-head`, `.rg-head-extra` and `.rg-name` in referenceGraph.css★: change both (`nodeWidth.test.ts` compares them).
// ADR-0609

import type { NodeText } from './nodeText'

const PADDING = 12 + 10
/** The widest border a node gets, in any theme (`--graph-ring-width` of e-ink, on a search match): a match must not cut a name that fitted before. */
const BORDER = 3
const HEAD_PX = 10
const HEAD_GAP = 6
const KIND_WEIGHT = 600
const KIND_SPACING = 0.06 * HEAD_PX
const EXTRA_WEIGHT = 400
const MOUNT_STATE_WEIGHT = 600
const NAME_PX = 12.5
const NAME_WEIGHT = 400

/** Above what the browser rounds the runs of a line up by (1/64 px each), so a text that just fits is not cut. */
const ROUNDING = 0.1

/** Width in px of `text` on one line, at `size` px and `weight`. */
export type TextWidth = (text: string, size: number, weight: number) => number

/** The node's whole box: its wider line, its padding and its border. */
export function fullNodeWidth(text: NodeText, textWidth: TextWidth): number {
  const kind = text.kindLabel.toUpperCase()
  let head = textWidth(kind, HEAD_PX, KIND_WEIGHT) + [...kind].length * KIND_SPACING
  if (text.extra !== null) head += HEAD_GAP + textWidth(text.extra, HEAD_PX, text.mountDown ? MOUNT_STATE_WEIGHT : EXTRA_WEIGHT)
  return Math.max(head, textWidth(text.name, NAME_PX, NAME_WEIGHT)) + PADDING + 2 * BORDER + ROUNDING
}

/** Measures in the font family of `el`. Without a canvas every text counts as too wide, so the columns get their greatest width and the names stay readable. */
export function canvasTextWidth(el: Element): TextWidth {
  const ctx = document.createElement('canvas').getContext('2d')
  if (!ctx) {
    console.warn('[referenceGraph] no 2d canvas: node texts not measured')
    return () => Infinity
  }
  const family = getComputedStyle(el).fontFamily
  return (text, size, weight) => {
    ctx.font = `${weight} ${size}px ${family}`
    return ctx.measureText(text).width
  }
}
