// ADR-0429: a popup opened from the slot renders in the window's top layer (a portal to the document body), not inside the slot —
//   at its natural size, kept on screen, and capped at the window size (`.rg-popup`). React Flow moves the graph with CSS
//   transforms, which would break a `position: fixed` popup placed inside it.
// A tooltip takes no pointer, so it cannot scroll: past the window it is clipped, and its content says how much it left out.
//   A popup the user can point at (menu, dialog) scrolls inside instead.

import { useLayoutEffect, useRef, useState, type ReactNode } from 'react'
import { createPortal } from 'react-dom'

import { clampMenuPosition } from '../../components/slot/SlotContextMenu'

interface PopupProps {
  /** The point it opens from, in window coordinates. */
  x: number
  y: number
  role: 'tooltip' | 'menu' | 'dialog'
  children: ReactNode
}

export default function Popup({ x, y, role, children }: PopupProps) {
  const ref = useRef<HTMLDivElement>(null)
  const [place, setPlace] = useState<{ left: number; top: number } | null>(null)

  // Placed again whenever its own size changes (content changed), not only when the point moves.
  useLayoutEffect(() => {
    const el = ref.current!
    const placeIt = () => {
      const box = el.getBoundingClientRect()
      setPlace(clampMenuPosition(x, y, box.width, box.height, window.innerWidth, window.innerHeight))
    }
    placeIt()
    const ro = new ResizeObserver(placeIt)
    ro.observe(el)
    return () => ro.disconnect()
  }, [x, y])

  return createPortal(
    <div
      ref={ref}
      role={role}
      className={role === 'tooltip' ? 'rg-popup rg-popup-tip' : 'rg-popup'}
      data-reference-graph-popup=""
      style={{ left: place?.left ?? 0, top: place?.top ?? 0, visibility: place ? 'visible' : 'hidden' }}
    >
      {children}
    </div>,
    document.body,
  )
}
