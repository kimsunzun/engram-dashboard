// The zoom after a zoom key, "120%", for a moment at the window's top right. Once per window (`App`).
// It takes no focus and no pointer: a press goes to what is under it.
// ADR-0589

import { useEffect } from 'react'

import { useZoomPercentStore } from '../../store/zoomPercentStore'
import { LAYER } from '../ui/layers'
import { TITLE_ROW_HEIGHT_VAR } from '../ui/modalStack'
import { PopupFrame } from '../ui/PopupSurface'

/** Chrome `zoom_bubble_view.cc`, `kBubbleCloseDelayDefault`. */
const SHOWN_MS = 1500

/** From the window's right edge and from the title row, in page px (Chrome without its tool bar, for the side). */
const EDGE_PX = 20
/** The box's height and 4 px under it: in a window too low for `EDGE_PX` the box stands higher, over the title row if need be, so the number is never cut off. */
const ROOM_PX = 42

export function ZoomPercent() {
  const { shown, hide } = useZoomPercentStore()

  useEffect(() => {
    if (shown === null) return
    const timer = setTimeout(hide, SHOWN_MS)
    return () => clearTimeout(timer)
  }, [shown, hide])

  return (
    // The empty box stays: a screen reader announces what comes into a live region that is there already.
    <div
      role="status"
      className="pointer-events-none fixed"
      style={{ fontFamily: 'var(--font-ui)', top: `min(var(${TITLE_ROW_HEIGHT_VAR}, 0px) + ${EDGE_PX}px, 100vh - ${ROOM_PX}px)`, right: EDGE_PX, zIndex: LAYER.zoomPercent }}
    >
      {shown !== null && (
        // One width for every number, 58% to 299%.
        <PopupFrame className="w-16 py-2 text-center text-[13px] leading-5 font-medium tabular-nums">{shown.percent}%</PopupFrame>
      )}
    </div>
  )
}
