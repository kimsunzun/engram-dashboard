// How large the zoom box (`ZoomPercent.tsx`) is, the same at every zoom, and where it stands. ★In window px★: the page grows with the zoom, so it is told
//   each length divided by it.
// ADR-0595

import type { CSSProperties } from 'react'

/** Its width for every number and language, and its height with 4 px under it. No window can be made smaller (`titleRow/minSizeReport.ts`), so the box is never cut off. */
export const ZOOM_BOX = { width: 176, height: 42 }

/** From the window's right edge and from the title row, or the notices under it (Chrome without its tool bar, for the side). */
export const ZOOM_BOX_EDGE = 20

/**
 * `top` · `left` in window px; `left` `null` = by the right edge. In a window too small for that the box stands nearer to the edges, over the title row
 * if need be.
 */
export function zoomBoxPlace(top: number, left: number | null, zoom: number): CSSProperties {
  const px = (length: number): string => `${length / zoom}px`
  const side = `clamp(0px, ${px(left ?? ZOOM_BOX_EDGE)}, 100vw - ${px(ZOOM_BOX.width)})`
  return {
    top: `clamp(0px, ${px(top)}, 100vh - ${px(ZOOM_BOX.height)})`,
    ...(left === null ? { right: side } : { left: side }),
  }
}
