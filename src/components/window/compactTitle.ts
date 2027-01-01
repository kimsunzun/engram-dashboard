// The look of the title row of every small window: a light window (`CompactTitleRow.tsx`) and a pop-out while its row is compact (`../layout/titleRow/TitleRow.tsx`,
//   `../layout/titleRow/CaptionButtons.tsx`, `../layout/TabBar.tsx`: the same nodes as the full row, dressed from here).
// ★A size or a colour of that row is written here and nowhere else★. Sizes are page px. The colours are the tab row's tokens, so the row dims with them under
//   `data-window-active="false"` (`styles/theme.css`). The one part from elsewhere: × has the colours of the window buttons (`BUTTON_CLASS` in `CaptionButtons.tsx`).
// ADR-0599

import type { CSSProperties } from 'react'

/** Height of the row, the line under it included. */
export const COMPACT_ROW_H = 32
const LINE = 1

// The title's box (what its hover fill covers) and × are as high, one above the other's middle.
const BOX_H = 24
/** What the row shows above and below them. Above a pop-out's title it moves the window, as the full row's own margin does (`TOP_GAP`). */
export const COMPACT_TOP_GAP = (COMPACT_ROW_H - BOX_H) / 2

/** From the window's edge to the title's box; what stands first in it, the icon or a title without one, starts `BOX_PAD_LEFT` further in. */
export const COMPACT_INSET = 5
const BOX_PAD_LEFT = 7
const BOX_PAD_RIGHT = 8
const ICON_GAP = 7

/** The kind's icon and the × alike. */
export const COMPACT_GLYPH = 15
export const COMPACT_GLYPH_STROKE = 1.75

/** Width of the box of a title with an icon, without its text. */
export const COMPACT_TITLE_PAD = BOX_PAD_LEFT + COMPACT_GLYPH + ICON_GAP + BOX_PAD_RIGHT

/** Height of a pop-out's tab bar, which stands under the gap and over the row's line. */
export const COMPACT_BAR_H = COMPACT_ROW_H - LINE - COMPACT_TOP_GAP

export const COMPACT_ROW: CSSProperties = {
  flexShrink: 0,
  height: COMPACT_ROW_H,
  boxSizing: 'border-box',
  background: 'var(--tab-bar-bg)',
  borderBottom: `${LINE}px solid var(--tab-bar-edge)`,
  fontFamily: 'var(--font-ui)',
  userSelect: 'none',
}

export const COMPACT_ICON: CSSProperties = {
  flexShrink: 0,
  color: 'var(--tab-text-inactive)',
  // A press on it goes to the box or the tab it stands in: a drag area counts only when it is itself what is pressed (`dragRegion.ts`).
  pointerEvents: 'none',
}

export const COMPACT_TITLE_BOX: CSSProperties = {
  height: BOX_H,
  boxSizing: 'border-box',
  display: 'flex',
  alignItems: 'center',
  gap: ICON_GAP,
  padding: `0 ${BOX_PAD_RIGHT}px 0 ${BOX_PAD_LEFT}px`,
  whiteSpace: 'nowrap',
  color: 'var(--tab-text)',
}

export const COMPACT_TITLE_TEXT: CSSProperties = {
  minWidth: 0,
  margin: 0,
  fontSize: 13,
  fontWeight: 500,
  overflow: 'hidden',
  textOverflow: 'ellipsis',
}

/** Behind a title that can be dragged, while the pointer is on it. */
export const COMPACT_TITLE_HOVER: CSSProperties = {
  position: 'absolute',
  top: 0,
  left: 0,
  right: 0,
  height: BOX_H,
  borderRadius: 5,
  background: 'var(--tab-hover-bg)',
  pointerEvents: 'none',
}

/** From the drawn circle of × to the window's right edge. */
const CLOSE_INSET = 6

export const COMPACT_CLOSE: CSSProperties = {
  position: 'relative',
  flexShrink: 0,
  width: BOX_H,
  height: BOX_H,
  margin: `${COMPACT_TOP_GAP}px ${CLOSE_INSET}px 0 0`,
  borderRadius: '50%',
}

/** Lies in × and takes the press between its circle and the window's top and right edges, so the corner of the window closes it, as in the full row; × is hovered there too. */
export const COMPACT_CLOSE_PRESS: CSSProperties = {
  position: 'absolute',
  top: -COMPACT_TOP_GAP,
  right: -CLOSE_INSET,
  bottom: 0,
  left: 0,
}
