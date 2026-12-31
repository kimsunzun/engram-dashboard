// How large the zoom box (`ZoomPercent.tsx`) is, the same at every zoom, and where it stands. ★In window px★: the page grows with the zoom, so it is told
//   each length divided by it.
// ADR-0595

import type { CSSProperties } from 'react'

/** Its width for every number and language, and its height with 4 px under it. No window can be made smaller (`titleRow/minSizeReport.ts`), so the box is never cut off. */
export const ZOOM_BOX = { width: 176, height: 42 }

/** From the window's right edge and from the title row, where it comes up (Chrome without its tool bar, for the side). */
export const ZOOM_BOX_EDGE = 20

/** `top` · `left` in window px, from the window's top left. Where the box would not be whole in the window it stands as near to that as it can, over the title row if need be. */
export function zoomBoxPlace(top: number, left: number, zoom: number): CSSProperties {
  const px = (length: number): string => `${length / zoom}px`
  return {
    top: `clamp(0px, ${px(top)}, 100vh - ${px(ZOOM_BOX.height)})`,
    left: `clamp(0px, ${px(left)}, 100vw - ${px(ZOOM_BOX.width)})`,
  }
}
