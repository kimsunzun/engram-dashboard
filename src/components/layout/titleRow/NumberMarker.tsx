// TRD S26-window-chrome §7-3: the visible window number badge — text = number only. ★It is not a pressable element★ — `pointer-events: none` so a press goes to
//   the parent (the title row — draggable area), and it is outside the Tab order (no `tabIndex`). The width grows with the number of digits and is not clipped (`metrics.ts`).
// It is hidden from screen readers — a bare 「1」 alone is read with no meaning, and the window identity is carried by the OS title (「<tab> - Engram:<n>」 · §4-4).

import type { CSSProperties, Ref } from 'react'

import { MARKER_MIN_W, MARKER_PAD } from './metrics'

/** `ref` = the badge element — the title row measures its width and includes it in the minimum window width (§7-7). `unseen` = only that: it takes no place in the row and is not drawn. */
export default function NumberMarker({ n, unseen = false, ref }: { n: number; unseen?: boolean; ref?: Ref<HTMLSpanElement> }) {
  return (
    <span ref={ref} data-testid="window-number" aria-hidden style={unseen ? UNSEEN_MARKER : MARKER}>
      {String(n)}
    </span>
  )
}

// ui-rules R41: centred in the whole row, on one line with the settings button and the window buttons (not with the tab text, which sits lower).
const MARKER: CSSProperties = {
  flex: '0 0 auto',
  alignSelf: 'stretch',
  minWidth: MARKER_MIN_W,
  boxSizing: 'border-box',
  padding: `0 ${MARKER_PAD}px`,
  borderBottom: '1px solid var(--tab-bar-edge)',
  display: 'flex',
  alignItems: 'center',
  justifyContent: 'center',
  whiteSpace: 'nowrap',
  fontSize: '12px',
  fontVariantNumeric: 'tabular-nums',
  color: 'var(--chrome-number-fg)',
  pointerEvents: 'none',
}

const UNSEEN_MARKER: CSSProperties = { ...MARKER, position: 'absolute', visibility: 'hidden' }
